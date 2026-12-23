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

mod evidence;
mod history;
#[cfg(test)]
mod turn_tests;
use evidence::report_summary;
use history::History;

const EDIT_LIMIT: usize = 3;
const TRIAL_LIMIT: usize = 3;
const READ_LIMIT: usize = 6;
const BIND_LIMIT: usize = 2;
const EXPECTATION_LIMIT: usize = 2;
const REPAIR_LIMIT: usize = 2;
const CHUNK_BYTES: usize = 6 * 1024;
const SAMPLE_BYTES: usize = 8192;

// Keep the turn, quotas and stop decision identical for the desktop and scripted tests.
trait AuthorRuntime {
    fn progress(&self, generate: &Generate, key: &'static str);
    fn dependencies_ready(&self, draft: &Workflow) -> bool;
    async fn author(
        &self, generate: &Generate, notes: &Requirements, context: &Value,
        diagnostics: &mut workflow::AuthorDiagnostics,
    ) -> Result<workflow::AuthorAction, AuthorError<&'static str>>;
    async fn debug(&self, store: &Workflows, run: DebugRun) -> Result<Value, &'static str>;
}

struct DesktopAuthor<'a> {
    app: &'a AppHandle,
    host: &'a ModuleHost,
}

impl AuthorRuntime for DesktopAuthor<'_> {
    fn progress(&self, generate: &Generate, key: &'static str) {
        let _ = self.app.emit_to(
            crate::settings::WINDOW,
            "workflow-agent-progress",
            json!({"session":generate.session,"request_id":generate.request_id,"key":key}),
        );
    }

    fn dependencies_ready(&self, draft: &Workflow) -> bool {
        self.host.dependencies_ready(draft)
    }

    async fn author(
        &self, generate: &Generate, notes: &Requirements, context: &Value,
        diagnostics: &mut workflow::AuthorDiagnostics,
    ) -> Result<workflow::AuthorAction, AuthorError<&'static str>> {
        self.host.author_workflow(
            workflow::AuthorPurpose::Draft, &generate.request, generate.profile.as_deref(),
            notes, context, diagnostics,
        ).await
    }

    async fn debug(&self, store: &Workflows, run: DebugRun) -> Result<Value, &'static str> {
        store.debug(self.app, self.host, run).await
    }
}

#[derive(Default)]
pub(super) struct AuthorSessions(Mutex<HashMap<String, AuthorSession>>);

#[derive(Default)]
struct AuthorSession {
    notes: Requirements,
    last_trial: Option<String>,
    last_scope: Option<TrialScope>,
    history: History,
    owner: Option<Option<String>>,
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
    pub(super) fn published(&self, session_id: &str, workflow_id: &str) {
        if let Some(session) = self.0.lock().unwrap().get_mut(session_id) {
            if session.owner == Some(None) {
                session.owner = Some(Some(workflow_id.to_owned()));
            }
        }
    }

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
    edits: usize,
    trials: usize,
    debug_requests: usize,
    reads: usize,
    bindings: usize,
    expectations: usize,
    repairs: usize,
}

impl Limits {
    fn take_action(&mut self, kind: AuthorKind) -> Result<(), &'static str> {
        let (used, limit, error) = match kind {
            AuthorKind::Draft | AuthorKind::Patch => (&mut self.edits, EDIT_LIMIT, "workflowAgentEditLimit"),
            AuthorKind::ReadWorkflow => (&mut self.reads, READ_LIMIT, "workflowAgentReadLimit"),
            AuthorKind::BindInput => (&mut self.bindings, BIND_LIMIT, "workflowAgentBindLimit"),
            AuthorKind::SetExpectation => (&mut self.expectations, EXPECTATION_LIMIT, "workflowAgentExpectationLimit"),
            // Explicit requests can return a cached report or fail before a run starts.
            AuthorKind::DebugWorkflow => (&mut self.debug_requests, TRIAL_LIMIT, "workflowAgentDebugLimit"),
            AuthorKind::Question | AuthorKind::Finish => return Ok(()),
        };
        if *used >= limit {
            return Err(error);
        }
        *used += 1;
        Ok(())
    }

    fn take_repair(&mut self) -> bool {
        if self.repairs >= REPAIR_LIMIT {
            return false;
        }
        self.repairs += 1;
        true
    }

    fn take_trial(&mut self) -> bool {
        if self.trials >= TRIAL_LIMIT {
            return false;
        }
        self.trials += 1;
        true
    }

    fn remaining(&self) -> Value {
        json!({
            "edits_remaining":EDIT_LIMIT-self.edits,
            "trial_runs_remaining":TRIAL_LIMIT-self.trials,
            "debug_requests_remaining":TRIAL_LIMIT-self.debug_requests,
            "reads_remaining":READ_LIMIT-self.reads,
            "bindings_remaining":BIND_LIMIT-self.bindings,
            "expectations_remaining":EXPECTATION_LIMIT-self.expectations,
            "repairs_remaining":REPAIR_LIMIT-self.repairs,
        })
    }
}

#[derive(Clone, PartialEq)]
struct TrialScope {
    launch: LaunchCondition,
    bindings: acquisition::BindingIds,
    attachment: bool,
}

impl TrialScope {
    fn new(generate: &Generate) -> Self {
        Self {
            launch: generate.launch_condition,
            bindings: generate.entry_bindings.clone(),
            attachment: generate.input_file.is_some(),
        }
    }
}

struct Turn {
    cancel: watch::Receiver<bool>,
    notes: Requirements,
    sample: Option<Arc<TestCase>>,
    uses_default: bool,
    replay_of: Option<String>,
    previous_trial: Option<String>,
    previous_scope: Option<TrialScope>,
    trial_scope: Option<TrialScope>,
    history: History,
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
            .filter(|record| record["revision"] == self.revision.as_str() && self.matches_case(record))
    }

    fn matches_case(&self, record: &Value) -> bool {
        self.sample.as_ref().is_some_and(|case| {
            record["sample_id"] == case.id
                && (record["test_case"]["revision"] == case.revision
                    || record["test_evaluation"]["case_revision"] == case.revision)
        })
    }

    fn preview_passed(&self, generate: &Generate) -> bool {
        self.current_trial().is_some()
            && self.verification == "workflowAgentPreviewPassed"
            && self.verification_error.is_none()
            && self.trial_scope.as_ref() == Some(&TrialScope::new(generate))
            && (generate.input_file.is_none() || self.file_alias.as_deref()
                .is_some_and(|alias| file_alias(generate.request.draft.as_ref(), alias)))
    }

    fn verification_scope(&self, generate: &Generate) -> &'static str {
        if self.trial_scope.as_ref() != Some(&TrialScope::new(generate)) {
            return "not_run";
        }
        self.current_trial().map(verification_scope).unwrap_or("not_run")
    }

    fn sample_gap(&self, generate: &Generate) -> Value {
        let Some(draft) = &generate.request.draft else { return Value::Null };
        let sample = self.sample.as_ref().map(|case| &case.sample);
        let present = |mode: &Modality| match mode {
            Modality::Text => sample.is_some_and(|s| s.text.is_some()),
            Modality::Audio => sample.is_some_and(|s| s.audio.is_some()),
            Modality::Image | Modality::Video => sample.is_some_and(|s| s.vision.is_some()),
            Modality::File | Modality::Document => self.sample_file.is_some(),
        };
        let required = draft.required_input_modalities();
        let absent = required.iter().filter(|mode| !present(mode)).collect::<Vec<_>>();
        json!({"required":required,"missing_sample_fields":absent,
            "attachment_pending":generate.input_file.is_some()
                && !self.file_alias.as_deref().is_some_and(|alias| file_alias(Some(draft),alias))})
    }

    fn snapshot(
        &self,
        generate: &Generate,
        selected_trial: Option<&Value>,
        selected_run: Option<&Value>,
        last_result: Value,
        validation_error: Option<Value>,
    ) -> Value {
        let previous_is_current = selected_trial.is_some_and(|record| {
            self.trial.is_none()
                && record["revision"] == self.revision
                && self.matches_case(record)
                && self.previous_trial.as_deref() == record["id"].as_str()
                && self.previous_scope.as_ref() == Some(&TrialScope::new(generate))
                && generate.input_file.is_none()
                && self.file_alias.is_none()
        });
        let applicable = self
            .current_trial()
            .or_else(|| selected_trial.filter(|_| previous_is_current));
        let mut context = self.history.snapshot();
        context["failure_evidence"] = json!(applicable.and_then(evidence::failure_evidence));
        context["last_trial"] = json!(applicable.map(|record|json!({
            "id":record["id"],"revision":record["revision"],
            "error":record["report"]["error"],"expectation_matched":record["expectation_matched"],
            "sample_revision":record["test_case"]["revision"],"check_revision":record["test_evaluation"]["case_revision"]})));
        context["selected_run"] =
            json!(selected_run.map(|record| self.scoped_report(record, false)));
        context["selected_trial"] =
            json!(selected_trial.map(|record| self.scoped_report(record, previous_is_current)));
        context["dependency_error"] = json!(generate
            .dependency_error
            .as_ref()
            .map(|_| "workflowDependenciesNotPrepared"));
        context["attached_input_file"] = json!(generate.input_file.as_ref().map(|_| "attached"));
        context["last_result"] = last_result;
        if let Some(issue) = validation_error {
            context["validation_error"] = issue;
        }
        context
    }

    fn scoped_report(&self, record: &Value, current: bool) -> Value {
        let mut summary = report_summary(record);
        summary["applies_to_current_draft"] = json!(current);
        if !current {
            summary["historical_failure"] = json!(evidence::failure_evidence(record));
        }
        summary["re_evaluated"] = json!(
            record["test_evaluation"]["case_revision"].is_string()
                && record["test_evaluation"]["case_revision"] != record["test_case"]["revision"]
        );
        summary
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
            "sample_available":true,"expectations_remaining":1,"reads_remaining":0,"trial_runs_remaining":0},
            "test_case":test_case,"last_result":report_summary(record)});
        let reply = host
            .author_workflow(
                workflow::AuthorPurpose::SuggestTestExpectation, &request, profile, &notes,
                &context, &mut Default::default(),
            )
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
        generate: Generate,
    ) -> Result<Value, &'static str> {
        self.generate_with(&DesktopAuthor { app, host }, generate).await
    }

    async fn generate_with(
        &self,
        runtime: &impl AuthorRuntime,
        mut generate: Generate,
    ) -> Result<Value, &'static str> {
        generate.request.validate()?;
        super::validate_node_efforts(generate.request.draft.as_ref(), &generate.node_efforts)?;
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
            if session.closed || session.owner.as_ref().is_some_and(|id| id != &generate.id) {
                return Err("workflowAgentRevisionChanged");
            }
            session.owner = Some(generate.id.clone());
            session.active = Some((generate.request_id.clone(), sender));
            Turn {
                cancel,
                notes: session.notes.clone(),
                sample,
                uses_default,
                replay_of: None,
                previous_trial: session.last_trial.clone(),
                previous_scope: session.last_scope.clone(),
                trial_scope: None,
                history: session.history.clone(),
                activity: Vec::new(),
                trial: None,
                revision: draft_revision(
                    generate.request.draft.as_ref(),
                    generate.profile.as_deref(),
                    generate.max_output_tokens,
                    &generate.node_efforts,
                ),
                changed: false,
                sample_file: None,
                file_alias: None,
                verification: "workflowAgentStructureChecked",
                verification_error: None,
                limits: Limits::default(),
            }
        };
        turn.history.local(&generate, &turn.revision);
        let initial_revision = turn.revision.clone();
        let result = self.author_turn(runtime, &mut generate, &mut turn).await;
        let mut sessions = self.authoring.0.lock().unwrap();
        if let Some(session) = sessions.get_mut(&generate.session) {
            if session.closed {
                sessions.remove(&generate.session);
                drop(sessions);
                let _ = fs::remove_dir_all(self.root.join("trials").join(&generate.session));
                return Err("workflowAgentCancelled");
            }
            if !session
                .active
                .as_ref()
                .is_some_and(|(id, _)| id == &generate.request_id)
            {
                return Err("workflowAgentCancelled");
            }
            session.active = None;
            if turn.cancelled() || session.owner.as_ref() != Some(&generate.id) {
                return Err("workflowAgentCancelled");
            }
            turn.history.baseline = Some(if result.is_ok() {
                turn.revision.clone()
            } else {
                initial_revision
            });
            session.history = turn.history;
            if result.is_ok() {
                session.notes = turn.notes;
                if let Some(id) = turn.trial.as_ref().and_then(|report| report["id"].as_str()) {
                    session.last_trial = Some(id.to_owned());
                    session.last_scope = turn.trial_scope;
                }
            }
        } else {
            return Err("workflowAgentCancelled");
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
        runtime: &impl AuthorRuntime,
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
        let mut message = String::new();
        let mut notice = None;
        let mut reasoning_fallback = false;
        let mut rejected_change = None;
        let mut exhausted = HashSet::new();
        let mut last_result = Value::Null;
        // Keep the rejection and its one-use reply together, outside turn history.
        let mut repair = None;
        while !turn.cancelled() {
            let (validation_error, prior_request) = repair.take().unzip();
            let mut context = turn.snapshot(generate,selected_trial.as_ref(),selected_run.as_ref(),
                last_result.take(),validation_error);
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
                "draft_present":generate.request.draft.is_some(),
                "last_trial":context["last_trial"],
                "sample_available":turn.sample_file.is_some() || turn.sample.as_ref().is_some_and(|case| !case.sample.is_empty()),
                "sample_source":turn.sample.as_ref().map(|case| case.input_source),
                "test_case_revision":turn.sample.as_ref().map(|case| &case.revision),
                "has_expectation":turn.sample.as_ref().is_some_and(|case| case.expectation.is_some()),
                "verification":turn.verification,
                "saved_workflow":selected.is_some(),
                "selected_run_id":selected_run.as_ref().map(|record| &record["id"]),
                "selected_trial_id":selected_trial.as_ref().map(|record| &record["id"]),
                "actions":turn.activity,
            });
            if let Value::Object(counts) = turn.limits.remaining() {
                context["state"].as_object_mut().unwrap().extend(counts);
            }
            if turn.trial.is_some() || turn.verification_error.is_some() {
                context["state"]["verification_scope"] = json!(turn.verification_scope(generate));
            }
            if let Some(code) = turn.verification_error {
                context["state"]["verification_error"] = json!(code);
                if code == "workflowSampleRequired" {
                    context["state"]["sample_gap"] = turn.sample_gap(generate);
                }
            }
            let mut diagnostics = prior_request.unwrap_or_default();
            let reply = tokio::select! {
                biased;
                _ = turn.cancel.changed() => break,
                reply = runtime.author(generate, &turn.notes, &context, &mut diagnostics) => reply,
            };
            if turn.cancelled() {
                break;
            }
            let user_turn = generate.request.turn;
            if diagnostics.reasoning_fallback() && !reasoning_fallback {
                reasoning_fallback = true;
                runtime.progress(generate, "workflowAgentReasoningFallback");
            }
            if let Err(error) = &reply {
                let event = match error {
                    AuthorError::Invalid(issue) => json!({"status":"rejected","base":turn.revision,
                        "applied":false,"issue":issue,"stage":"author","request":diagnostics}),
                    AuthorError::Provider(code) => {
                        json!({"status":"incomplete","base":turn.revision,
                        "applied":false,"stage":"author","reason":code,"request":diagnostics})
                    }
                };
                turn.history.record(user_turn, event);
            }
            let reply = match reply {
                Ok(reply) => reply,
                Err(AuthorError::Invalid(issue)) if turn.limits.take_repair() => {
                    if matches!(issue.action, Some(AuthorKind::Draft | AuthorKind::Patch)) {
                        rejected_change = Some(issue.code);
                    }
                    repair = Some((json!(issue), diagnostics.into_repair()));
                    last_result = context["last_result"].take();
                    runtime.progress(generate, "workflowAgentRepairing");
                    continue;
                }
                Err(error) if turn.changed || turn.trial.is_some() => {
                    notice = Some(error.code());
                    break;
                }
                Err(error) => return Err(error.code()),
            };
            let prior_trial = turn.trial.as_ref().map(|record| record["id"].clone());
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
            if let Err(code) = turn.limits.take_action(kind) {
                turn.history.record(user_turn, json!({"status":"rejected","kind":kind,
                    "base":turn.revision,"applied":false,"issue":{"code":code},"request":diagnostics}));
                if matches!(kind, AuthorKind::Draft | AuthorKind::Patch) {
                    rejected_change = Some(code);
                }
                // Allow a different action, but never loop on an exhausted category.
                if !exhausted.insert(code) {
                    notice = Some(code);
                    break;
                }
                last_result = json!({"error":code,"applied":false,"revision":turn.revision});
                continue;
            }
            let target = args
                .node
                .as_ref()
                .or(args.script.as_ref())
                .or(args.parameter.as_ref())
                .or(args.report.as_ref())
                .or(args.alias.as_ref())
                .or(args.change_id.as_ref())
                .map(|name| clipped(name, 128).to_owned());
            if let Some(candidate) = reply.candidate {
                rejected_change = None;
                runtime.progress(generate, "workflowAgentChecking");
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
                generate.node_efforts.retain(|id, _| candidate.nodes.iter()
                    .any(|node| node.id == *id && node.kind.model_modalities().is_some()));
                let revision = draft_revision(Some(&candidate), generate.profile.as_deref(),
                    generate.max_output_tokens, &generate.node_efforts);
                turn.history.record(user_turn,history::change(generate.request.draft.as_ref(),&candidate,
                    &turn.revision,&revision,launch_changed));
                if launch_changed || revision != turn.revision {
                    turn.revision = revision;
                    turn.verification = "workflowAgentStructureChecked";
                    turn.verification_error = None;
                }
                generate.request.draft = Some(candidate);
                turn.changed = true;
                message = reply.message;
                context["last_result"] = if let Err(error) = sample_result {
                    turn.verification_error = Some(error);
                    json!({"error":error})
                } else if run && (generate.input_file.is_none() || turn.sample.is_some()) {
                    self.preview(runtime, generate, turn).await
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
                    turn.trial = None;
                    turn.verification = "workflowAgentStructureChecked";
                    turn.verification_error = None;
                    turn.changed = true;
                    json!({"alias":alias,"bound":true})
                } else {
                    json!({"error":"workflowInputBindings"})
                };
            } else if kind == AuthorKind::ReadWorkflow {
                runtime.progress(generate, "workflowAgentReading");
                let draft = generate
                    .request
                    .draft
                    .as_ref()
                    .or(selected.as_ref().map(|item| &item.workflow));
                context["last_result"] = self
                    .read_author_evidence(
                        generate,
                        draft,
                        selected_run.as_ref(),
                        &turn.history,
                        args,
                    )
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
                    Ok(_) => self.preview(runtime, generate, turn).await,
                    Err(error) => json!({"error":error}),
                };
            } else if kind == AuthorKind::SetExpectation {
                context["last_result"] = self
                    .set_test_expectation(generate, turn, args)
                    .unwrap_or_else(|error| json!({"error":error}));
            }
            last_result = context["last_result"].take();
            let outcome = &last_result;
            let executed = turn
                .trial
                .as_ref()
                .is_some_and(|record| Some(&record["id"]) != prior_trial.as_ref());
            let status = match kind {
                AuthorKind::ReadWorkflow => "read",
                AuthorKind::SetExpectation => "evaluation",
                AuthorKind::BindInput => "binding",
                _ if executed => "trial",
                _ => "result",
            };
            let activity = json!({
                "kind":kind,"target":if outcome["error"].is_null() && outcome["available"] != false {
                    target
                } else {None},"revision":turn.revision,"report":outcome["id"],
                "error":outcome["error"],"expectation_matched":outcome["expectation_matched"]
            });
            let mut event = activity.clone();
            event["status"] = json!(status);
            event["new_execution"] = json!(executed);
            event["request"] = json!(diagnostics);
            let completed = executed && rejected_change.is_none() && turn.preview_passed(generate);
            if executed {
                event["verification_scope"] = json!(turn.verification_scope(generate));
            }
            if completed {
                event["completed_by_preview"] = json!(true);
            }
            turn.history.record(user_turn, event);
            turn.activity.push(activity);
            if completed {
                break;
            }
        }
        if turn.cancelled() {
            return Err("workflowAgentCancelled");
        }
        Ok(json!({
            "message":message, "notice":notice,
            "reasoning_fallback":reasoning_fallback,
            "draft":if turn.changed { generate.request.draft.as_ref() } else { None },
            "node_efforts":generate.node_efforts,
            "launch_condition":generate.launch_condition,
            "verification": if turn.changed || turn.trial.is_some() { Some(turn.verification) } else { None },
            "verification_error":turn.verification_error,
            "verification_scope":turn.verification_scope(generate),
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
        if turn.current_trial().is_none() {
            turn.verification = "workflowAgentStructureChecked";
        }
        Ok(json!({"test_case_revision":turn.sample.as_ref().map(|case| &case.revision)}))
    }

    async fn preview(
        &self,
        runtime: &impl AuthorRuntime,
        generate: &Generate,
        turn: &mut Turn,
    ) -> Value {
        if let Some(record) = turn.current_trial() {
            return report_summary(record);
        }
        if let Some(candidate) = generate.request.draft.as_ref().filter(|draft| draft.scripted_input().is_some()) {
            if turn.sample.as_ref().is_none_or(|case| !supports_sample(candidate, &case.sample, turn.sample_file.is_some())) {
                turn.verification_error = Some("workflowSampleRequired");
                // Checking missing inputs does not execute the workflow or lock the sample.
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
            if !runtime.dependencies_ready(candidate) {
                return Err("workflowDependenciesNotPrepared");
            }
            let sample = turn
                .sample
                .as_ref()
                .filter(|sample| supports_sample(candidate, &sample.sample, turn.sample_file.is_some()))
                .ok_or("workflowSampleRequired")?;
            if turn.cancelled() {
                return Err("workflowAgentCancelled");
            }
            if !turn.limits.take_trial() {
                return Err("workflowAgentTrialLimit");
            }
            let key = if turn.limits.trials == 1 {
                "workflowTesting"
            } else {
                "workflowAgentRetesting"
            };
            runtime.progress(generate, key);
            let run = DebugRun {
                choose_file: false,
                session: generate.session.clone(),
                workflow_id: generate.id.clone(),
                profile: generate.profile.clone(),
                max_output_tokens: generate.max_output_tokens,
                node_efforts: generate.node_efforts.clone(),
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
            let record = tokio::select! {
                biased;
                _ = turn.cancel.changed() => Err("workflowAgentCancelled"),
                result = runtime.debug(self, run) => result,
            }?;
            if record["request_id"] != generate.request_id || record["revision"] != turn.revision {
                return Err("workflowAgentRevisionChanged");
            }
            if !turn.matches_case(&record) {
                return Err("workflowTestCaseChanged");
            }
            Ok(record)
        }
        .await;
        match trial {
            Ok(record) => {
                turn.verification = verification(&record);
                turn.verification_error = None;
                let summary = report_summary(&record);
                turn.trial_scope = Some(TrialScope::new(generate));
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
        history: &History,
        args: AuthorArguments,
    ) -> Result<Value, &'static str> {
        if let Some(id) = args.change_id {
            let Some(event) = history.read(&id) else {
                return Ok(json!({"available":false,"reason":"change_unavailable"}));
            };
            if args.revision.as_ref().is_some_and(|rev| {
                !["revision", "to", "base"]
                    .into_iter()
                    .any(|key| event[key] == *rev)
            }) {
                return Err("workflowAgentRevisionChanged");
            }
            let mut result = chunk(&event.to_string(), args.offset)?;
            result["change_id"] = json!(id);
            return Ok(result);
        }
        if let Some(id) = args.report {
            if args.offset > 0 && matches!(id.as_str(), "latest" | "latest_failed" | "latest_trial")
            {
                return Err("workflowAgentRevisionChanged");
            }
            let report = self.author_report(generate, selected, &id)?;
            let record_id = report["id"]
                .as_str()
                .filter(|id| valid_id(id))
                .ok_or("workflowMissing")?;
            if args
                .revision
                .as_ref()
                .is_some_and(|rev| report["revision"] != *rev)
            {
                return Err("workflowAgentRevisionChanged");
            }
            let directory = if report["status"].is_string() {
                let workflow = generate.id.as_deref().ok_or("workflowMissing")?;
                self.root.join("runs").join(workflow).join(record_id)
            } else {
                self.trial_directory(&generate.session, record_id)?
            };
            let view = evidence::read_report_evidence(&directory, &report, args.node.as_deref());
            let mut result = chunk(&view.to_string(), args.offset)?;
            result["report"] = json!(record_id);
            result["revision"] = report["revision"].clone();
            return Ok(result);
        }
        let draft = draft.ok_or("workflowMissing")?;
        let revision = draft_revision(
            Some(draft),
            generate.profile.as_deref(),
            generate.max_output_tokens,
            &generate.node_efforts,
        );
        if args.revision.as_ref().is_some_and(|rev| rev != &revision)
            || (args.offset > 0 && args.revision.is_none())
        {
            return Err("workflowAgentRevisionChanged");
        }
        let text = if let Some(id) = args.node {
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
        };
        let mut result = chunk(&text, args.offset)?;
        result["revision"] = json!(revision);
        result["source"] = json!(if generate.request.draft.is_some() {
            "current_workflow"
        } else {
            "saved_workflow"
        });
        Ok(result)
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
    efforts: &synumi_refinement::NodeEfforts,
) -> String {
    let bytes = if efforts.is_empty() {
        serde_json::to_vec(&(workflow, profile, max_output_tokens))
    } else {
        serde_json::to_vec(&(workflow, profile, max_output_tokens, efforts))
    }.expect("serializable workflow revision");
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

fn verification(record: &Value) -> &'static str {
    match verification_scope(record) {
        "execution_failed" | "expectation_mismatch" => "workflowAgentPreviewFailed",
        "execution_only" | "expectation_matched" => "workflowAgentPreviewPassed",
        _ => "workflowAgentPreviewPartial",
    }
}

// Scope describes the report. Only a fresh execution matched to the current
// request, revision, sample and bindings can actually complete a turn.
fn verification_scope(record: &Value) -> &'static str {
    if !record["report"]["error"].is_null() {
        return "execution_failed";
    }
    if record["expectation_matched"] == false {
        return "expectation_mismatch";
    }
    let expected = !record["test_case"]["expectation"].is_null() || !record["test_evaluation"].is_null();
    if expected && record["expectation_matched"] != true {
        return "expectation_not_checked";
    }
    for node in record["report"]["nodes"].as_array().into_iter().flatten() {
        if node["status"] == "skipped" {
            return "skipped_nodes";
        }
        if node["actions"].as_array().into_iter().flatten().any(|a| a["status"] == "preview") {
            return "simulated_action";
        }
    }
    if !matches!(record["report"]["delivery"].as_str(), Some("displayed" | "executed")) {
        return "delivery_unverified";
    }
    if expected { "expectation_matched" } else { "execution_only" }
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
    fn each_action_has_an_independent_limit_and_terminal_replies_are_free() {
        let mut limits = Limits::default();
        for _ in 0..REPAIR_LIMIT {
            assert!(limits.take_repair());
        }
        assert!(!limits.take_repair());
        for (kind, count, code) in [
            (AuthorKind::ReadWorkflow, READ_LIMIT, "workflowAgentReadLimit"),
            (AuthorKind::SetExpectation, EXPECTATION_LIMIT, "workflowAgentExpectationLimit"),
            (AuthorKind::BindInput, BIND_LIMIT, "workflowAgentBindLimit"),
            (AuthorKind::DebugWorkflow, TRIAL_LIMIT, "workflowAgentDebugLimit"),
            (AuthorKind::Draft, EDIT_LIMIT, "workflowAgentEditLimit"),
        ] {
            for _ in 0..count {
                limits.take_action(kind).unwrap();
            }
            assert_eq!(limits.take_action(kind), Err(code));
        }
        assert_eq!(limits.take_action(AuthorKind::Patch), Err("workflowAgentEditLimit"));
        for _ in 0..TRIAL_LIMIT {
            assert!(limits.take_trial());
        }
        assert!(!limits.take_trial());
        limits.take_action(AuthorKind::Finish).unwrap();
        limits.take_action(AuthorKind::Question).unwrap();
        assert!(limits.remaining().as_object().unwrap().values().all(|count| count == 0));
    }

    #[test]
    fn rejection_and_read_preserve_failure_until_the_draft_or_execution_scope_changes() {
        let mut generate: Generate = serde_json::from_value(json!({
            "session":"s","request_id":"r","request":{"turn":1,"instruction":"fix"}
        }))
        .unwrap();
        let case = TestCase::new(Sample::default(), CaseSource::User);
        let mut report = json!({"id":"t2","revision":"r4","sample_id":case.id,
            "test_case":case.snapshot(),
            "report":{"error":"workflowProgramFailed","nodes":[{"status":"failed","id":"format",
                "error":"workflowProgramFailed","program_stage":"load","program_fault":"unsupported_export"}]}});
        let mut turn = Turn {
            cancel: watch::channel(false).1,
            notes: Default::default(),
            sample: Some(Arc::new(case)),
            uses_default: true,
            replay_of: None,
            previous_trial: Some("t2".into()),
            previous_scope: Some(TrialScope::new(&generate)),
            trial_scope: None,
            history: History::default(),
            activity: vec![],
            trial: Some(report.clone()),
            revision: "r4".into(),
            changed: true,
            sample_file: None,
            file_alias: None,
            verification: "workflowAgentPreviewFailed",
            verification_error: None,
            limits: Limits::default(),
        };
        let error = json!({"path":"scripts","expected":"array"});
        turn.history
            .record(1, json!({"status":"rejected","base":"r4","issue":error}));
        let rejected = turn.snapshot(&generate, None, None, Value::Null, Some(error));
        assert_eq!(
            rejected["failure_evidence"]["detail"],
            "unsupported keyword: export"
        );
        assert_eq!(rejected["validation_error"]["expected"], "array");
        turn.history
            .record(1, json!({"status":"read","revision":"r4"}));
        let read = turn.snapshot(&generate, None, None, json!({"content":"source"}), None);
        assert_eq!(read["failure_evidence"], rejected["failure_evidence"]);
        assert!(read.get("validation_error").is_none());
        assert_eq!(read["changes"][0]["status"], "rejected");
        turn.revision = "r5".into();
        assert!(
            turn.snapshot(&generate, None, None, Value::Null, None)["failure_evidence"].is_null()
        );
        turn.trial = None;
        turn.revision = "r4".into();
        let previous = |turn: &Turn, g: &Generate, r: &Value| {
            turn.snapshot(g, Some(r), None, Value::Null, None)
        };
        assert_eq!(
            previous(&turn, &generate, &report)["selected_trial"]["applies_to_current_draft"],
            true
        );
        generate.launch_condition = LaunchCondition::OpenForm;
        assert!(previous(&turn, &generate, &report)["last_trial"].is_null());
        generate.launch_condition = LaunchCondition::MatchInput;
        generate
            .entry_bindings
            .insert("file".into(), "different".into());
        assert!(previous(&turn, &generate, &report)["last_trial"].is_null());
        generate.entry_bindings.clear();
        let case = Arc::make_mut(turn.sample.as_mut().unwrap());
        case.revise();
        let revision = case.revision.clone();
        assert!(previous(&turn, &generate, &report)["last_trial"].is_null());
        report["test_evaluation"] = json!({"case_revision":revision});
        let checked = previous(&turn, &generate, &report);
        assert_eq!(checked["selected_trial"]["re_evaluated"], true);
        assert_eq!(checked["last_trial"]["id"], "t2");
        assert_eq!(turn.limits.trials, 0);
    }

    #[test]
    fn closing_a_session_discards_history_and_cancels_the_matching_request() {
        let sessions = AuthorSessions::default();
        let (sender, cancel) = watch::channel(false);
        let mut session = AuthorSession::default();
        session.active = Some(("r1".into(), sender));
        session.history.record(1, json!({"status":"read"}));
        sessions.0.lock().unwrap().insert("test".into(), session);
        sessions.cancel(&json!({"session":"test","request_id":"other"}));
        assert!(!*cancel.borrow());
        assert!(sessions.close("test"));
        assert!(*cancel.borrow());
        assert!(sessions.0.lock().unwrap()["test"].closed);
        sessions.0.lock().unwrap().get_mut("test").unwrap().active = None;
        assert!(!sessions.close("test"));
        assert!(sessions.0.lock().unwrap().is_empty());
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
        let empty = Default::default();
        let revision = draft_revision(Some(&draft), None, limit, &empty);
        let id = draft.nodes.iter().find(|node| node.kind.model_modalities().is_some()).unwrap().id.clone();
        let efforts = serde_json::from_value(json!({id:"low"})).unwrap();
        assert_ne!(draft_revision(Some(&draft), None, limit, &efforts), revision);
        assert_eq!(draft_revision(Some(&draft.clone()), None, limit, &empty), revision);
        assert_ne!(draft_revision(Some(&draft), None, OutputTokenLimit::try_from(4096).unwrap(), &empty), revision);
        assert_ne!(
            draft_revision(Some(&draft), Some("another-profile"), limit, &empty),
            revision
        );
        let mut revised = draft;
        revised.name = "Meeting notes".into();
        assert_ne!(draft_revision(Some(&revised), None, limit, &empty), revision);
    }

    #[test]
    fn a_preview_or_uncovered_path_is_partial_and_an_assertion_failure_is_reported() {
        let mut report = json!({"report":{"delivery":"preview","nodes":[],"error":null}});
        assert_eq!(verification_scope(&report), "delivery_unverified");
        assert_eq!(verification(&report), "workflowAgentPreviewPartial");
        report["report"]["delivery"] = json!("displayed");
        assert_eq!(verification_scope(&report), "execution_only");
        assert_eq!(verification(&report), "workflowAgentPreviewPassed");
        report["test_case"]["expectation"] = json!({"kind":"text","text":"done"});
        assert_eq!(verification_scope(&report), "expectation_not_checked");
        assert_eq!(verification(&report), "workflowAgentPreviewPartial");
        report["expectation_matched"] = json!(true);
        assert_eq!(verification_scope(&report), "expectation_matched");
        assert_eq!(verification(&report), "workflowAgentPreviewPassed");
        report["report"]["nodes"] = json!([{"status":"ok","actions":[{"status":"preview","target":"PRIVATE"}]}]);
        assert_eq!(verification_scope(&report), "simulated_action");
        assert_eq!(verification(&report), "workflowAgentPreviewPartial");
        assert!(!evidence::failure_evidence(&report).unwrap().to_string().contains("PRIVATE"));
        report["report"]["nodes"] = json!([{"status":"skipped"}]);
        assert_eq!(verification_scope(&report), "skipped_nodes");
        assert_eq!(verification(&report), "workflowAgentPreviewPartial");
        report["expectation_matched"] = json!(false);
        assert_eq!(verification_scope(&report), "expectation_mismatch");
        assert_eq!(verification(&report), "workflowAgentPreviewFailed");
    }
}
