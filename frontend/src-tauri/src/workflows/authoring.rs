use super::test_cases::{CaseAddress, CaseSource, TestCase};
use synumi_refinement::OutputTokenLimit;
use super::{acquisition, read_report, reports, valid_id, AppHandle, DebugRun, Generate, LaunchCondition, ModuleHost, Workflows};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
    sync::{Arc, Mutex},
};
use synumi_refinement::modules::workflow::{
    self, AuthorArguments, AuthorError, AuthorKind, AuthorRequest, Input, Modality, Requirements, Sample, Workflow,
};
use tauri::Emitter;
use tokio::sync::watch;

const TOOL_LIMIT: usize = 6;
const REPAIR_LIMIT: usize = 2;
const TRIAL_LIMIT: usize = 2;
const CHUNK_BYTES: usize = 6 * 1024;
const SAMPLE_BYTES: usize = 8192;

#[derive(Default)]
pub(super) struct AuthorSessions(Mutex<HashMap<String, AuthorSession>>);

#[derive(Default)]
struct AuthorSession {
    notes: Requirements,
    last_trial: Option<String>,
    activity: Vec<Value>,
    active: Option<(String, watch::Sender<bool>)>,
    pending_cancel: Option<String>,
    closed: bool,
}

pub(super) struct TrialMetadata {
    pub launch_condition: LaunchCondition,
    pub file: Option<workflow::FileSnapshot>,
    pub request: String,
    pub revision: String,
}

impl Generate {
    fn launch_pinned(&self) -> bool {
        self.id.is_some() || self.launch_edited
    }

    fn select_launch(&mut self, candidate: &Workflow, suggestion: Option<LaunchCondition>) {
        if self.launch_pinned() {
            return;
        }
        if candidate.interactive_input().is_some() {
            self.launch_condition = LaunchCondition::OpenForm;
        } else if let Some(condition) = suggestion {
            self.launch_condition = condition;
        } else if candidate.scripted_input().is_some_and(|(spec, _)| spec.sources.values().any(|kind| *kind == Input::Microphone)) {
            self.launch_condition = LaunchCondition::OpenForm;
        } else if self.request.draft.as_ref().is_some_and(|draft| draft.interactive_input().is_some()) {
            self.launch_condition = LaunchCondition::MatchInput;
        }
    }
}

impl AuthorSessions {
    pub(super) fn cancel(&self, value: &Value) {
        if let (Some(session_id), Some(request_id)) = (
            value["session"].as_str().filter(|id| valid_id(id)),
            value["request_id"].as_str().filter(|id| valid_id(id)),
        ) {
            let mut sessions = self.0.lock().unwrap();
            let session = sessions.entry(session_id.to_owned()).or_default();
            if let Some((id, signal)) = &session.active {
                if id == request_id {
                    signal.send_replace(true);
                }
            } else {
                session.pending_cancel = Some(request_id.to_owned());
            }
        }
    }

    // Let the active request release its work before deleting its directory.
    pub(super) fn close(&self, id: &str) -> bool {
        let mut sessions = self.0.lock().unwrap();
        if let Some(session) = sessions.get_mut(id) {
            if let Some((_, signal)) = &session.active {
                session.closed = true;
                signal.send_replace(true);
                return true;
            }
        }
        sessions.remove(id);
        false
    }

    pub(super) fn close_all(&self) -> HashSet<String> {
        let mut active = HashSet::new();
        self.0.lock().unwrap().retain(|id, session| {
            if let Some((_, signal)) = &session.active {
                active.insert(id.clone());
                session.closed = true;
                signal.send_replace(true);
                true
            } else {
                false
            }
        });
        active
    }
}

#[derive(Default)]
struct Limits {
    actions: usize,
    trials: usize,
    repairs: usize,
}

impl Limits {
    fn take_repair(&mut self) -> bool {
        // Charge the rejected action and reserve room for its replacement.
        if self.repairs == REPAIR_LIMIT || self.actions + 1 >= TOOL_LIMIT {
            return false;
        }
        self.repairs += 1;
        self.actions += 1;
        true
    }

    fn take_trial(&mut self, automatic: bool) -> bool {
        if self.trials == TRIAL_LIMIT || (automatic && self.actions == TOOL_LIMIT) {
            return false;
        }
        self.trials += 1;
        self.actions += usize::from(automatic);
        true
    }
}

struct Turn {
    cancel: watch::Receiver<bool>,
    notes: Requirements,
    sample: Option<Arc<TestCase>>,
    uses_default: bool,
    replay_of: Option<String>,
    previous_trial: Option<String>,
    previous_activity: Vec<Value>,
    activity: Vec<Value>,
    trial: Option<Value>,
    revision: String,
    changed: bool,
    sample_file: Option<workflow::FileSnapshot>,
    file_alias: Option<String>,
    verification: &'static str,
    verification_error: Option<&'static str>,
    limits: Limits,
}

impl Turn {
    fn cancelled(&self) -> bool {
        *self.cancel.borrow()
    }

    fn current_trial(&self) -> Option<&Value> {
        self.trial
            .as_ref()
            .filter(|record| record["revision"] == self.revision.as_str())
    }
}

impl Workflows {
    pub(super) async fn manual_debug(
        &self,
        app: &AppHandle,
        host: &ModuleHost,
        run: DebugRun,
    ) -> Result<Value, &'static str> {
        let address = CaseAddress {
            session: run.session.clone(),
            workflow: run.workflow_id.clone(),
        };
        let case = self
            .load_test_case(&address)?
            .filter(|case| !case.sample.is_empty() && case.expectation.is_none());
        let draft = case.as_ref().filter(|_| !run.choose_file).map(|_| run.workflow.clone());
        let profile = run.profile.clone();
        let mut record = self.debug(app, host, run).await?;
        if let (Some(case), Some(draft)) = (case, draft) {
            if record["test_case"]["revision"] == case.revision.as_str() {
                if let Err(error) = self
                    .suggest_manual_expectation(
                        host,
                        &address,
                        profile.as_deref(),
                        case,
                        draft,
                        &mut record,
                    )
                    .await
                {
                    record["test_expectation_notice"] = json!(error);
                }
            }
        }
        Ok(record)
    }

    async fn suggest_manual_expectation(
        &self,
        host: &ModuleHost,
        address: &CaseAddress,
        profile: Option<&str>,
        mut case: TestCase,
        draft: Workflow,
        record: &mut Value,
    ) -> Result<(), &'static str> {
        let notes = self
            .authoring
            .0
            .lock()
            .unwrap()
            .get(&address.session)
            .map(|session| session.notes.clone())
            .unwrap_or_default();
        let request = AuthorRequest {
            instruction: "Review this completed first test. Propose the intended expected result with set_expectation if the workflow requirements establish one. Treat the observed result as evidence, including missing items or errors.".into(),
            turn: 1, recent: Vec::new(), draft: Some(draft), input_modalities: Vec::new(),
            input_source: None,
        };
        let mut test_case = case.snapshot();
        test_case["text"] = json!(case.sample.text.as_deref().map(|text| clipped(text, 4096)));
        let context = json!({"state":{"test_case_revision":case.revision,"has_expectation":false,
            "sample_available":true,"tool_calls_remaining":1,"trial_runs_remaining":0},
            "test_case":test_case,"last_result":report_summary(record)});
        let reply = host
            .author_workflow(&request, profile, &notes, &context)
            .await.map_err(|error| error.code())?;
        if reply.kind != AuthorKind::SetExpectation {
            return Ok(());
        }
        let args = reply.arguments;
        if args.case_revision.as_deref() != Some(case.revision.as_str()) {
            return Err("workflowTestCaseChanged");
        }
        let expectation = args.expectation.ok_or("workflowTestExpectationInvalid")?;
        expectation.validate()?;
        let revision = case.revision.clone();
        case.set_expectation(Some(expectation), CaseSource::Agent);
        case.revise();
        self.update_test_case(address, Some(&revision), &case)?;
        super::evaluate_test_case(record, &case);
        let id = record["id"].as_str().ok_or("workflowMissing")?;
        super::save_report(&self.trial_directory(&address.session, id)?, record)?;
        record["default_test_case"] = case.view();
        Ok(())
    }

    pub(super) async fn generate(
        &self,
        app: &AppHandle,
        host: &ModuleHost,
        mut generate: Generate,
    ) -> Result<Value, &'static str> {
        generate.request.validate()?;
        if !valid_id(&generate.session) || !valid_id(&generate.request_id) {
            return Err("workflowInvalidRequest");
        }
        if generate.input_file.as_deref().is_some_and(|path| {
            path.len() > 4096 || path.contains('\0')
                || !Path::new(path).is_absolute() || !Path::new(path).is_file()
        }) {
            return Err("workflowInputEntryInvalid");
        }
        let address = case_address(&generate);
        let saved_case = self.load_test_case(&address)?.map(Arc::new);
        let supplied = generate.sample.take().filter(|sample| !sample.is_empty());
        let uses_default = supplied.is_none();
        let sample = supplied
            .map(|sample| Arc::new(TestCase::new(sample, CaseSource::User)))
            .or(saved_case);
        let (sender, cancel) = watch::channel(false);
        let mut turn = {
            let mut sessions = self.authoring.0.lock().unwrap();
            let session = sessions.entry(generate.session.clone()).or_default();
            if session.active.is_some() {
                return Err("workflowAgentBusy");
            }
            if session.pending_cancel.take().as_deref() == Some(generate.request_id.as_str()) {
                return Err("workflowAgentCancelled");
            }
            session.active = Some((generate.request_id.clone(), sender));
            Turn {
                cancel,
                notes: session.notes.clone(),
                sample,
                uses_default,
                replay_of: None,
                previous_trial: session.last_trial.clone(),
                previous_activity: session.activity.clone(),
                activity: Vec::new(),
                trial: None,
                revision: draft_revision(
                    generate.request.draft.as_ref(),
                    generate.profile.as_deref(),
                    generate.max_output_tokens,
                ),
                changed: false,
                sample_file: None,
                file_alias: None,
                verification: "workflowAgentStructureChecked",
                verification_error: None,
                limits: Limits::default(),
            }
        };
        let result = self.author_turn(app, host, &mut generate, &mut turn).await;
        let mut sessions = self.authoring.0.lock().unwrap();
        if let Some(session) = sessions.get_mut(&generate.session) {
            if session.closed {
                sessions.remove(&generate.session);
                drop(sessions);
                let _ = fs::remove_dir_all(self.root.join("trials").join(&generate.session));
                return Err("workflowAgentCancelled");
            }
            session.active = None;
            if turn.cancelled() {
                return Err("workflowAgentCancelled");
            }
            session.notes = turn.notes;
            if !turn.activity.is_empty() {
                session.activity = turn.activity;
            }
            if let Some(id) = turn.trial.as_ref().and_then(|report| report["id"].as_str()) {
                session.last_trial = Some(id.to_owned());
            }
        }
        let mut result = result?;
        if let Some(alias) = turn.file_alias.filter(|alias| file_alias(generate.request.draft.as_ref(), alias)) {
            let entry = self.entries.as_ref().map_err(|error| *error)?.bind_file(
                generate.input_file.as_deref().ok_or("workflowInputBindingFileRequired")?,
            );
            match entry {
                Ok(entry_id) => { generate.entry_bindings.insert(alias, entry_id); }
                Err(error) => result["notice"] = json!(error),
            }
        }
        result["entry_bindings"] = json!(generate.entry_bindings);
        Ok(result)
    }

    async fn author_turn(
        &self,
        app: &AppHandle,
        host: &ModuleHost,
        generate: &mut Generate,
        turn: &mut Turn,
    ) -> Result<Value, &'static str> {
        let selected = generate
            .id
            .as_deref()
            .map(|id| self.saved(id))
            .transpose()?;
        let selected_run = selected
            .as_ref()
            .zip(generate.history.as_deref())
            .map(|(item, id)| self.report(&item.id, id))
            .transpose()?;
        let selected_trial = generate
            .include_trial
            .as_deref()
            .or(turn.previous_trial.as_deref())
            .and_then(|id| self.trial_directory(&generate.session, id).ok())
            .and_then(|path| read_report(&path).ok());
        let mut context = json!({
            "selected_run":selected_run.as_ref().map(report_summary),
            "selected_trial":selected_trial.as_ref().map(report_summary),
            "dependency_error":generate.dependency_error.as_deref().map(|error| clipped(error, 1024)),
            "previous_activity":(!turn.previous_activity.is_empty()).then_some(&turn.previous_activity),
            "attached_input_file":generate.input_file.as_deref()
                .and_then(|path| Path::new(path).file_name()?.to_str()),
        });
        let mut message = String::new();
        let mut notice = None;
        let mut rejected_change = None;
        while !turn.cancelled() {
            context["input_bindings"] = self.entries.as_ref().ok().zip(generate.request.draft.as_ref())
                .map(|(entries, draft)| entries.binding_status(draft, &generate.entry_bindings, turn.file_alias.as_deref()))
                .unwrap_or_default();
            context["test_case"] = turn
                .sample
                .as_ref()
                .map(|case| {
                    let mut summary = case.snapshot();
                    summary["text"] =
                        json!(case.sample.text.as_deref().map(|text| clipped(text, 1024)));
                    summary["default"] = json!(turn.uses_default);
                    summary
                })
                .unwrap_or_default();
            context["state"] = json!({
                "launch_condition":generate.launch_condition,
                "launch_pinned":generate.launch_pinned(),
                "revision":turn.revision,
                "profile":generate.profile,
                "workflow_max_output_tokens":generate.max_output_tokens,
                "tool_calls_remaining":TOOL_LIMIT - turn.limits.actions,
                "trial_runs_remaining":TRIAL_LIMIT - turn.limits.trials,
                "sample_available":turn.sample_file.is_some() || turn.sample.as_ref().is_some_and(|case| !case.sample.is_empty()),
                "sample_source":turn.sample.as_ref().map(|case| case.input_source),
                "test_case_revision":turn.sample.as_ref().map(|case| &case.revision),
                "has_expectation":turn.sample.as_ref().is_some_and(|case| case.expectation.is_some()),
                "verification":turn.verification,
                "saved_workflow":selected.is_some(),
                "selected_run_id":selected_run.as_ref().map(|record| &record["id"]),
                "selected_trial_id":selected_trial.as_ref().map(|record| &record["id"]),
                "actions":turn.activity,
                "last_trial":turn.current_trial().map(|record| json!({"id":record["id"],
                    "revision":record["revision"],"error":record["report"]["error"],
                    "expectation_matched":record["expectation_matched"]})),
            });
            let reply = tokio::select! {
                biased;
                _ = turn.cancel.changed() => break,
                reply = host.author_workflow(&generate.request, generate.profile.as_deref(), &turn.notes, &context) => reply,
            };
            let reply = match reply {
                Ok(reply) => reply,
                Err(AuthorError::Invalid(issue)) if turn.limits.take_repair() => {
                    if matches!(issue.action, Some(AuthorKind::Draft | AuthorKind::Patch)) {
                        rejected_change = Some(issue.code);
                    }
                    context["validation_error"] = json!(issue);
                    progress(app, generate, "workflowAgentRepairing");
                    continue;
                }
                Err(error) if turn.changed || turn.trial.is_some() => {
                    notice = Some(error.code());
                    break;
                }
                Err(error) => return Err(error.code()),
            };
            context.as_object_mut().unwrap().remove("validation_error");
            let kind = reply.kind;
            let args = reply.arguments;
            if kind == AuthorKind::Finish {
                if let Some(error) = rejected_change {
                    if !turn.changed && turn.trial.is_none() {
                        return Err(error);
                    }
                    notice = Some(error);
                    break;
                }
            }
            if matches!(kind, AuthorKind::Finish | AuthorKind::Question) {
                workflow::merge_requirements(&mut turn.notes, args.requirements, generate.request.turn);
                if !reply.message.trim().is_empty() {
                    message = reply.message;
                }
                break;
            }
            if turn.limits.actions == TOOL_LIMIT {
                notice = Some("workflowAgentActionLimit");
                break;
            }
            turn.limits.actions += 1;
            let target = args
                .alias
                .as_ref()
                .or(args.node.as_ref())
                .or(args.script.as_ref())
                .or(args.parameter.as_ref())
                .or(args.report.as_ref())
                .map(|name| clipped(name, 128).to_owned());
            if let Some(candidate) = reply.candidate {
                rejected_change = None;
                progress(app, generate, "workflowAgentChecking");
                let previous_launch = generate.launch_condition;
                generate.select_launch(&candidate, args.suggested_launch_condition);
                let launch_changed = previous_launch != generate.launch_condition;
                if launch_changed {
                    turn.trial = None;
                }
                let run = launch_changed || workflow::execution_changed(
                    generate.request.draft.as_ref(),
                    &candidate,
                );
                let sample_result = self.select_sample(generate, turn, &candidate, &args);
                workflow::merge_requirements(
                    &mut turn.notes,
                    args.requirements,
                    generate.request.turn,
                );
                let revision =
                    draft_revision(Some(&candidate), generate.profile.as_deref(), generate.max_output_tokens);
                if launch_changed || revision != turn.revision {
                    turn.revision = revision;
                    turn.verification = "workflowAgentStructureChecked";
                    turn.verification_error = None;
                }
                generate.request.draft = Some(candidate);
                turn.changed = true;
                if !reply.message.trim().is_empty() {
                    message = reply.message;
                }
                context["last_result"] = if let Err(error) = sample_result {
                    turn.verification_error = Some(error);
                    json!({"error":error})
                } else if run && (generate.input_file.is_none() || turn.sample.is_some()) {
                    self.preview(app, host, generate, turn, true).await
                } else {
                    json!({"revision":turn.revision,"status":turn.verification})
                };
            } else if kind == AuthorKind::BindInput {
                context["last_result"] = if args.revision.as_deref() != Some(turn.revision.as_str()) {
                    json!({"error":"workflowAgentRevisionChanged"})
                } else if generate.input_file.is_none() {
                    json!({"error":"workflowInputBindingFileRequired"})
                } else if let Some(alias) = args.alias.filter(|alias| file_alias(generate.request.draft.as_ref(), alias)) {
                    turn.file_alias = Some(alias.clone());
                    turn.changed = true;
                    json!({"alias":alias,"bound":true})
                } else {
                    json!({"error":"workflowInputBindings"})
                };
            } else if kind == AuthorKind::ReadWorkflow {
                progress(app, generate, "workflowAgentReading");
                let draft = generate
                    .request
                    .draft
                    .as_ref()
                    .or(selected.as_ref().map(|item| &item.workflow));
                context["last_result"] = self
                    .read_author_evidence(generate, draft, selected_run.as_ref(), args)
                    .unwrap_or_else(|error| json!({"error":error}));
            } else if kind == AuthorKind::DebugWorkflow {
                let sample_result = if let Some(report) =
                    args.report.as_deref().filter(|_| turn.limits.trials == 0)
                {
                    self.select_replay(generate, turn, selected_run.as_ref(), report)
                } else {
                    generate
                        .request
                        .draft
                        .as_ref()
                        .map(|draft| self.select_sample(generate, turn, draft, &args))
                        .transpose()
                        .map(|_| ())
                };
                context["last_result"] = match sample_result {
                    Ok(_) => self.preview(app, host, generate, turn, false).await,
                    Err(error) => json!({"error":error}),
                };
            } else if kind == AuthorKind::SetExpectation {
                context["last_result"] = self
                    .set_test_expectation(generate, turn, args)
                    .unwrap_or_else(|error| json!({"error":error}));
            }
            let outcome = &context["last_result"];
            turn.activity.push(json!({
                "kind":kind,"target":target,"revision":turn.revision,"report":outcome["id"],
                "error":outcome["error"],"expectation_matched":outcome["expectation_matched"],
                "evidence":outcome["content"].as_str().or_else(|| outcome["result"].as_str())
                    .map(|text| clipped(text, 256)),
            }));
        }
        if turn.cancelled() {
            return Err("workflowAgentCancelled");
        }
        Ok(json!({
            "message":message, "notice":notice,
            "draft":if turn.changed { generate.request.draft.as_ref() } else { None },
            "launch_condition":generate.launch_condition,
            "verification": if turn.changed || turn.trial.is_some() { Some(turn.verification) } else { None },
            "verification_error":turn.verification_error,
            "revision":turn.revision, "trial":turn.current_trial(),
            "test_case":self.load_test_case(&case_address(generate))?.map(|case| case.view()),
        }))
    }

    fn select_sample(
        &self,
        generate: &Generate,
        turn: &mut Turn,
        workflow: &Workflow,
        args: &AuthorArguments,
    ) -> Result<(), &'static str> {
        if workflow.attachment_modality().is_none() {
            turn.sample_file = None;
        } else {
            if let Some(file) = &args.sample_file {
                let snapshot = workflow::FileSnapshot::synthetic(&file.name, &file.text)
                    .ok_or("workflowSampleRequired")?;
                if turn.limits.trials > 0 && turn.sample_file.as_ref() != Some(&snapshot) {
                    return Err("workflowTestCaseChanged");
                }
                turn.sample_file = Some(snapshot);
                if turn.sample.is_none() {
                    let sample = Sample { text: args.sample_text.clone(), ..Default::default() };
                    sample.validate()?;
                    turn.sample = Some(Arc::new(TestCase::new(sample, CaseSource::Agent)));
                    turn.uses_default = false;
                }
            }
            return Ok(());
        }
        if turn.limits.trials != 0
            || !workflow
                .input_spec()
                .is_some_and(|(_, modes)| modes == [Modality::Text])
            || !args.one_off
                && !args.replace_sample
                && turn
                    .sample
                    .as_ref()
                    .is_some_and(|case| !case.sample.is_empty())
        {
            return Ok(());
        }
        let Some(text) = args.sample_text.as_ref().filter(|text| {
            !text.trim().is_empty() && text.len() <= SAMPLE_BYTES && !text.contains('\0')
        }) else {
            return Ok(());
        };
        let sample = Sample {
            text: Some(text.clone()),
            ..Default::default()
        };
        if args.one_off {
            turn.sample = Some(Arc::new(TestCase::new(sample, CaseSource::User)));
            turn.uses_default = false;
            return Ok(());
        }
        let prior = turn.sample.as_deref();
        if args.replace_sample
            && (!turn.uses_default
                || prior.map(|case| case.revision.as_str()) != args.case_revision.as_deref())
        {
            return Err("workflowTestCaseChanged");
        }
        let mut candidate = prior
            .cloned()
            .unwrap_or_else(|| TestCase::new(Sample::default(), CaseSource::Agent));
        candidate.sample = sample;
        candidate.input_source = if args.replace_sample {
            CaseSource::User
        } else {
            CaseSource::Agent
        };
        candidate.revise();
        self.update_test_case(
            &case_address(generate),
            prior.map(|case| case.revision.as_str()),
            &candidate,
        )?;
        turn.sample = Some(Arc::new(candidate));
        turn.uses_default = true;
        Ok(())
    }

    fn select_replay(
        &self,
        generate: &Generate,
        turn: &mut Turn,
        selected: Option<&Value>,
        report: &str,
    ) -> Result<(), &'static str> {
        let record = self.author_report(generate, selected, report)?;
        let id = record["id"].as_str().ok_or("workflowMissing")?;
        let trial = self.trial_directory(&generate.session, id)?;
        let workflow = if trial.join(".synumi-run.json").is_file() {
            None
        } else {
            Some(generate.id.clone().ok_or("workflowMissing")?)
        };
        let address = super::records::ReportAddress {
            id: id.into(),
            session: generate.session.clone(),
            workflow,
        };
        turn.sample = Some(Arc::new(self.case_from_record(&address)?));
        turn.uses_default = false;
        turn.sample_file = None;
        turn.replay_of = Some(id.to_owned());
        Ok(())
    }

    fn set_test_expectation(
        &self,
        generate: &Generate,
        turn: &mut Turn,
        args: AuthorArguments,
    ) -> Result<Value, &'static str> {
        let expected = args.expectation.ok_or("workflowTestExpectationInvalid")?;
        expected.validate()?;
        let case = turn
            .sample
            .as_ref()
            .filter(|_| turn.uses_default)
            .ok_or("workflowSampleRequired")?;
        if args.case_revision.as_deref() != Some(case.revision.as_str()) {
            return Err("workflowTestCaseChanged");
        }
        if !args.replace_expectation
            && (case.expectation.is_some() || turn.current_trial().is_none())
        {
            return Err("workflowTestExpectationProtected");
        }
        let mut updated = case.as_ref().clone();
        updated.set_expectation(
            Some(expected),
            if args.replace_expectation {
                CaseSource::User
            } else {
                CaseSource::Agent
            },
        );
        updated.revise();
        self.update_test_case(&case_address(generate), Some(&case.revision), &updated)?;
        let fill_first_result = case.expectation.is_none();
        if let Some(record) = turn
            .trial
            .as_mut()
            .filter(|record| fill_first_result && record["revision"] == turn.revision.as_str())
        {
            super::evaluate_test_case(record, &updated);
            let id = record["id"].as_str().ok_or("workflowMissing")?;
            super::save_report(&self.trial_directory(&generate.session, id)?, record)?;
            turn.verification = verification(record);
            turn.sample = Some(Arc::new(updated));
            return Ok(report_summary(record));
        }
        turn.sample = Some(Arc::new(updated));
        Ok(json!({"test_case_revision":turn.sample.as_ref().map(|case| &case.revision)}))
    }

    async fn preview(
        &self,
        app: &AppHandle,
        host: &ModuleHost,
        generate: &Generate,
        turn: &mut Turn,
        automatic: bool,
    ) -> Value {
        if let Some(record) = turn.current_trial() {
            return report_summary(record);
        }
        if let Some(candidate) = generate.request.draft.as_ref().filter(|draft| draft.scripted_input().is_some()) {
            if turn.sample.as_ref().is_none_or(|case| !supports_sample(candidate, &case.sample, turn.sample_file.is_some())) {
                turn.verification_error = Some("workflowSampleRequired");
                if turn.cancelled() || !turn.limits.take_trial(automatic) {
                    return json!({"error":"workflowAgentActionLimit","revision":turn.revision});
                }
                if let Ok(workspace) = self.capture_workspace() {
                    let result = tokio::select! {
                        biased;
                        _ = turn.cancel.changed() => return json!({"error":"workflowAgentCancelled"}),
                        result = acquisition::preview_input(candidate, workspace.path(), None, generate.launch_condition) => result,
                    };
                    return json!({"input_acquisition":{"empty":result.diagnostic()},"error":"workflowSampleRequired",
                        "revision":turn.revision});
                }
            }
        }
        let trial = async {
            let candidate = generate.request.draft.as_ref().ok_or("workflowMissing")?;
            if !host.dependencies_ready(candidate) {
                return Err("workflowDependenciesNotPrepared");
            }
            let sample = turn
                .sample
                .as_ref()
                .filter(|sample| supports_sample(candidate, &sample.sample, turn.sample_file.is_some()))
                .ok_or("workflowSampleRequired")?;
            if turn.cancelled() || !turn.limits.take_trial(automatic) {
                return Err("workflowAgentActionLimit");
            }
            let key = if turn.limits.trials == 1 {
                "workflowTesting"
            } else {
                "workflowAgentRetesting"
            };
            progress(app, generate, key);
            let run = DebugRun {
                choose_file: false,
                session: generate.session.clone(),
                workflow_id: generate.id.clone(),
                profile: generate.profile.clone(),
                max_output_tokens: generate.max_output_tokens,
                source: None,
                workflow: candidate.clone(),
                sample: sample.sample.clone(),
                real_actions: false,
                author: Some(TrialMetadata {
                    launch_condition: generate.launch_condition,
                    file: turn.sample_file.clone(),
                    request: generate.request_id.clone(),
                    revision: turn.revision.clone(),
                }),
                test_case: Some(Arc::clone(sample)),
                replay_of: turn.replay_of.clone(),
            };
            tokio::select! {
                biased;
                _ = turn.cancel.changed() => Err("workflowAgentCancelled"),
                result = self.debug(app, host, run) => result,
            }
        }
        .await;
        match trial {
            Ok(record) => {
                turn.verification = verification(&record);
                turn.verification_error = None;
                let summary = report_summary(&record);
                turn.trial = Some(record);
                summary
            }
            Err(error) => {
                turn.verification_error = Some(error);
                json!({"revision":turn.revision,"status":turn.verification,"error":error})
            }
        }
    }

    fn read_author_evidence(
        &self,
        generate: &Generate,
        draft: Option<&Workflow>,
        selected: Option<&Value>,
        args: AuthorArguments,
    ) -> Result<Value, &'static str> {
        let text = if let Some(id) = args.report {
            let report = self.author_report(generate, selected, &id)?;
            if matches!(id.as_str(), "latest" | "latest_failed" | "latest_trial")
                && args.node.is_none()
            {
                return Ok(report_summary(&report));
            }
            match args.node {
                Some(id) => {
                    let record_id = report["id"].as_str().ok_or("workflowMissing")?;
                    let trial = self.trial_directory(&generate.session, record_id)?;
                    let directory = if trial.join(".synumi-run.json").is_file() {
                        trial
                    } else {
                        let workflow = generate.id.as_deref().ok_or("workflowMissing")?;
                        self.root.join("runs").join(workflow).join(record_id)
                    };
                    super::records::node_details(&directory, &report, &id)
                        .ok_or("workflowMissing")?
                        .to_string()
                }
                None => report.to_string(),
            }
        } else {
            let draft = draft.ok_or("workflowMissing")?;
            if args.revision.as_deref().is_some_and(|revision| {
                revision != draft_revision(Some(draft), generate.profile.as_deref(), generate.max_output_tokens)
            }) {
                return Err("workflowAgentRevisionChanged");
            }
            if let Some(id) = args.node {
                let node = draft
                    .nodes
                    .iter()
                    .find(|node| node.id == id)
                    .ok_or("workflowMissing")?;
                let routes = draft
                    .routes
                    .iter()
                    .filter(|item| item.from == id || item.to == id)
                    .collect::<Vec<_>>();
                let wires = draft
                    .wires
                    .iter()
                    .filter(|item| item.from == id || item.to == id)
                    .collect::<Vec<_>>();
                json!({"node":node,"routes":routes,"wires":wires}).to_string()
            } else if let Some(path) = args.script {
                draft.scripts.get(&path).ok_or("workflowMissing")?.clone()
            } else if let Some(name) = args.parameter {
                let parameter = draft.parameters.get(&name).ok_or("workflowMissing")?;
                serde_json::to_string(parameter).map_err(|_| "workflowInvalidRequest")?
            } else {
                workflow::workflow_index(draft).to_string()
            }
        };
        chunk(&text, args.offset)
    }

    fn author_report(
        &self,
        generate: &Generate,
        selected: Option<&Value>,
        id: &str,
    ) -> Result<Value, &'static str> {
        if let Some(record) = selected.filter(|record| record["id"] == id) {
            return Ok(record.clone());
        }
        match id {
            "latest" | "latest_failed" => {
                let workflow = generate.id.as_deref().ok_or("workflowMissing")?;
                let _guard = self.history.lock().unwrap();
                reports(&self.root.join("runs").join(workflow))
                    .into_iter()
                    .find(|report| id == "latest" || report["status"] == "failed")
                    .ok_or("workflowMissing")
            }
            "latest_trial" => reports(&self.root.join("trials").join(&generate.session))
                .into_iter()
                .next()
                .ok_or("workflowMissing"),
            _ => read_report(&self.trial_directory(&generate.session, id)?).or_else(|_| {
                let workflow = generate.id.as_deref().ok_or("workflowMissing")?;
                self.report(workflow, id)
            }),
        }
    }
}

fn progress(app: &AppHandle, request: &Generate, key: &'static str) {
    let _ = app.emit_to(
        crate::settings::WINDOW,
        "workflow-agent-progress",
        json!({
            "session":request.session,"request_id":request.request_id,"key":key,
        }),
    );
}

fn file_alias(draft: Option<&Workflow>, alias: &str) -> bool {
    draft.and_then(Workflow::scripted_input)
        .and_then(|(input, _)| input.sources.get(alias)) == Some(&Input::File)
}

fn case_address(request: &Generate) -> CaseAddress {
    CaseAddress {
        session: request.session.clone(),
        workflow: request.id.clone(),
    }
}

pub(super) fn draft_revision(
    workflow: Option<&Workflow>, profile: Option<&str>, max_output_tokens: OutputTokenLimit,
) -> String {
    let bytes = serde_json::to_vec(&(workflow, profile, max_output_tokens))
        .expect("serializable workflow revision");
    URL_SAFE_NO_PAD.encode(Sha256::digest(bytes))
}

fn supports_sample(workflow: &Workflow, sample: &Sample, file: bool) -> bool {
    workflow.input_spec().is_some_and(|(_, modes)| {
        let accepts_vision = modes.contains(&Modality::Image) || modes.contains(&Modality::Video);
        (sample.text.is_none() || modes.contains(&Modality::Text))
            && (sample.audio.is_none() || modes.contains(&Modality::Audio))
            && (sample.vision.is_none() || accepts_vision)
            && (!file || workflow.attachment_modality().is_some())
            && (file || !sample.is_empty())
    })
}

fn clipped(text: &str, max_bytes: usize) -> &str {
    &text[..text.floor_char_boundary(text.len().min(max_bytes))]
}

fn chunk(text: &str, start: usize) -> Result<Value, &'static str> {
    if start > text.len() || !text.is_char_boundary(start) {
        return Err("workflowInvalidRequest");
    }
    let content = clipped(&text[start..], CHUNK_BYTES);
    let next = start + content.len();
    Ok(json!({"offset":start,"content":content,"next_offset":(next < text.len()).then_some(next)}))
}

fn report_summary(record: &Value) -> Value {
    let report = &record["report"];
    let path = report["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|node| node["status"] != "skipped")
        .map(|node| json!([node["id"], node["status"], node["exit"], node["error"]]))
        .collect::<Vec<_>>();
    json!({
        "id":record["id"],"revision":record["revision"],"sample_id":record["sample_id"],
        "sample_source":record["sample_source"],"path":path,"delivery":report["delivery"],
        "error":report["error"],"expectation_matched":record["expectation_matched"],
        "test_case":record["test_case"]["revision"],"test_evaluation":record["test_evaluation"],
        "input_acquisition":record["input_acquisition"],"launch_condition":record["launch_condition"],
        "result":record["result"].as_str().map(|text| clipped(text, 512)),
    })
}

fn verification(record: &Value) -> &'static str {
    if !record["report"]["error"].is_null() || record["expectation_matched"] == false {
        "workflowAgentPreviewFailed"
    } else if record["report"]["delivery"] == "preview"
        || record["report"]["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|node| {
                node["status"] == "skipped"
                    || node["actions"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|action| action["status"] == "preview")
            })
    {
        "workflowAgentPreviewPartial"
    } else {
        "workflowAgentPreviewPassed"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_forms_open_automatically_but_user_launch_choices_survive_edits() {
        let mut generate: Generate = serde_json::from_value(json!({
            "session":"session","request_id":"request","request":{"turn":1,"instruction":"Capture"}
        })).unwrap();
        let form: Workflow = serde_json::from_value(json!({
            "version":6,"name":"Capture","nodes":[
                {"id":"source","name":"Capture","type":"input","mode":"interactive","modalities":["image"],
                 "fields":[{"modality":"image","label":"Capture","required":true,"methods":["screenshot"]}]}
            ],"routes":[],"wires":[]
        })).unwrap();
        let script = workflow::default_polish(&Value::Null);
        generate.select_launch(&form, None);
        assert_eq!(generate.launch_condition, LaunchCondition::OpenForm);
        generate.request.draft = Some(form.clone());
        generate.select_launch(&script, None);
        assert_eq!(generate.launch_condition, LaunchCondition::MatchInput);
        generate.select_launch(&script, Some(LaunchCondition::OpenForm));
        assert_eq!(generate.launch_condition, LaunchCondition::OpenForm);
        generate.launch_edited = true;
        generate.select_launch(&script, Some(LaunchCondition::MatchInput));
        assert_eq!(generate.launch_condition, LaunchCondition::OpenForm);
        generate.id = Some("published".into());
        generate.launch_edited = false;
        generate.launch_condition = LaunchCondition::MatchInput;
        generate.select_launch(&form, Some(LaunchCondition::OpenForm));
        assert_eq!(generate.launch_condition, LaunchCondition::MatchInput);
    }

    #[tokio::test]
    async fn author_preview_uses_the_selected_input_contract() {
        let mut flow = workflow::default_polish(&Value::Null);
        let path = flow.scripted_input().unwrap().0.script.clone();
        flow.scripts.insert(path, r#"
            async function run(input) {
                if (!input.hasFormInput) return {status:"ready", data:{text:"matched"}};
                const read = await input.read("$form", "text");
                if (read.source !== "$form" || input.lastCopyAgeMs !== null) throw Error();
                return {status:"ready", data:read.data};
            }
        "#.into());
        for (launch, expected) in [(LaunchCondition::OpenForm, "submitted"), (LaunchCondition::MatchInput, "matched")] {
            let sample = workflow::Data::text("submitted".into());
            let outcome = acquisition::preview_input(&flow, &std::env::temp_dir(), Some(sample), launch).await;
            let workflow::InputOutcome::Ready { data, .. } = outcome else { panic!("preview failed") };
            assert_eq!(data.text.as_deref(), Some(expected));
        }
    }

    #[test]
    fn repairs_share_one_turn_budget_and_reserve_a_replacement_action() {
        let mut limits = Limits::default();
        assert!(limits.take_repair());
        assert!(limits.take_trial(true));
        assert!(limits.take_repair());
        assert!(!limits.take_repair());
        assert_eq!((limits.actions, limits.trials), (3, 1));
        let mut nearly_full = Limits { actions: TOOL_LIMIT - 1, ..Limits::default() };
        assert!(!nearly_full.take_repair());
        assert_eq!(nearly_full.actions, TOOL_LIMIT - 1);
    }

    #[test]
    fn preview_actions_share_the_limit_with_explicit_tool_actions() {
        let mut limits = Limits {
            actions: 3,
            ..Limits::default()
        };
        assert!(limits.take_trial(true));
        assert_eq!(limits.actions, 4);
        assert!(limits.take_trial(false));
        assert_eq!(limits.actions, 4);
        assert!(!limits.take_trial(false));
        limits = Limits {
            actions: TOOL_LIMIT,
            ..Limits::default()
        };
        assert!(!limits.take_trial(true));
    }

    #[test]
    fn reads_complete_utf8_chunks_by_offset() {
        let text = "a".to_owned() + &"会议事项".repeat(1700);
        let first = chunk(&text, 0).unwrap();
        let offset = first["next_offset"].as_u64().unwrap() as usize;
        assert!(text.is_char_boundary(offset));
        assert_eq!(first["content"].as_str().unwrap(), &text[..offset]);
        assert_eq!(chunk(&text, offset).unwrap()["offset"], offset as u64);
        assert!(chunk(&text, 2).is_err());
    }

    #[test]
    fn revision_tracks_the_draft_profile_and_execution_limit() {
        let draft = workflow::default_polish(&Value::Null);
        let limit = OutputTokenLimit::default();
        let revision = draft_revision(Some(&draft), None, limit);
        assert_eq!(draft_revision(Some(&draft.clone()), None, limit), revision);
        assert_ne!(draft_revision(Some(&draft), None, OutputTokenLimit::try_from(4096).unwrap()), revision);
        assert_ne!(
            draft_revision(Some(&draft), Some("another-profile"), limit),
            revision
        );
        let mut revised = draft;
        revised.name = "Meeting notes".into();
        assert_ne!(draft_revision(Some(&revised), None, limit), revision);
    }

    #[test]
    fn a_preview_or_uncovered_path_is_partial_and_an_assertion_failure_is_reported() {
        let mut report = json!({"report":{"delivery":"preview","nodes":[],"error":null}});
        assert_eq!(verification(&report), "workflowAgentPreviewPartial");
        report["report"]["delivery"] = json!("displayed");
        assert_eq!(verification(&report), "workflowAgentPreviewPassed");
        report["expectation_matched"] = json!(false);
        assert_eq!(verification(&report), "workflowAgentPreviewFailed");
    }
}
