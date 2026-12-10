use super::{read_report, reports, valid_id, AppHandle, DebugRun, Generate, ModuleHost, Workflows};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs,
    sync::{Arc, Mutex},
};
use synumi_refinement::modules::workflow::{
    self, AuthorArguments, AuthorKind, Modality, Requirements, Sample, Workflow,
};
use tauri::Emitter;
use tokio::sync::watch;
use uuid::Uuid;

const TOOL_LIMIT: usize = 6;
const TRIAL_LIMIT: usize = 2;
const CHUNK_BYTES: usize = 6 * 1024;
const SAMPLE_BYTES: usize = 8192;

#[derive(Default)]
pub(super) struct AuthorSessions(Mutex<HashMap<String, AuthorSession>>);

#[derive(Default)]
struct AuthorSession {
    notes: Requirements,
    sample: Option<Arc<TrialSample>>,
    last_trial: Option<String>,
    activity: Vec<Value>,
    active: Option<(String, watch::Sender<bool>)>,
    pending_cancel: Option<String>,
    closed: bool,
}

#[derive(Clone)]
struct TrialSample {
    id: String,
    source: &'static str,
    sample: Sample,
    expected: Option<String>,
}

pub(super) struct TrialMetadata {
    pub request: String,
    pub revision: String,
    pub sample: String,
    pub sample_source: &'static str,
    pub expected: Option<String>,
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

struct Limits {
    actions: usize,
    trials: usize,
}

impl Limits {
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
    sample: Option<Arc<TrialSample>>,
    previous_trial: Option<String>,
    previous_activity: Vec<Value>,
    activity: Vec<Value>,
    trial: Option<Value>,
    revision: String,
    changed: bool,
    verification: &'static str,
    verification_error: Option<&'static str>,
    limits: Limits,
}

impl Turn {
    fn cancelled(&self) -> bool {
        *self.cancel.borrow()
    }

    fn select_sample(&mut self, workflow: &Workflow, args: &AuthorArguments) {
        if self.limits.trials == 0 {
            if let Some(expected) = args
                .expected_text
                .as_ref()
                .filter(|text| text.len() <= SAMPLE_BYTES)
            {
                if let Some(sample) = self.sample.as_mut() {
                    Arc::make_mut(sample).expected = Some(expected.clone());
                }
            }
        }
        if self.sample.is_none()
            && workflow
                .input()
                .is_some_and(|(_, modes)| modes == [Modality::Text])
        {
            if let Some(text) = args.sample_text.as_ref().filter(|text| {
                !text.trim().is_empty() && text.len() <= SAMPLE_BYTES && !text.contains('\0')
            }) {
                self.sample = Some(Arc::new(TrialSample {
                    id: Uuid::new_v4().to_string(),
                    source: "generated",
                    sample: Sample {
                        text: Some(text.clone()),
                        ..Default::default()
                    },
                    expected: args
                        .expected_text
                        .as_ref()
                        .filter(|text| text.len() <= SAMPLE_BYTES)
                        .cloned(),
                }));
            }
        }
    }

    fn current_trial(&self) -> Option<&Value> {
        self.trial
            .as_ref()
            .filter(|record| record["revision"] == self.revision.as_str())
    }
}

impl Workflows {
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
            let supplied = generate.sample.take().map(|sample| {
                Arc::new(TrialSample {
                    id: Uuid::new_v4().to_string(),
                    source: "provided",
                    sample,
                    expected: None,
                })
            });
            let sample = supplied
                .or_else(|| session.sample.clone())
                .map(|mut sample| {
                    if sample.expected.is_some() {
                        Arc::make_mut(&mut sample).expected = None;
                    }
                    sample
                });
            Turn {
                cancel,
                notes: session.notes.clone(),
                sample,
                previous_trial: session.last_trial.clone(),
                previous_activity: session.activity.clone(),
                activity: Vec::new(),
                trial: None,
                revision: draft_revision(
                    generate.request.draft.as_ref(),
                    generate.profile.as_deref(),
                ),
                changed: false,
                verification: "workflowAgentStructureChecked",
                verification_error: None,
                limits: Limits {
                    actions: 0,
                    trials: 0,
                },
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
            session.sample = turn.sample;
            if !turn.activity.is_empty() {
                session.activity = turn.activity;
            }
            if let Some(id) = turn.trial.as_ref().and_then(|report| report["id"].as_str()) {
                session.last_trial = Some(id.to_owned());
            }
        }
        result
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
        });
        let mut message = String::new();
        let mut notice = None;
        while !turn.cancelled() {
            context["state"] = json!({
                "revision":turn.revision,
                "profile":generate.profile,
                "tool_calls_remaining":TOOL_LIMIT - turn.limits.actions,
                "trial_runs_remaining":TRIAL_LIMIT - turn.limits.trials,
                "sample_available":turn.sample.is_some(),
                "sample_source":turn.sample.as_ref().map(|sample| sample.source),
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
                Err(error) if turn.changed || turn.trial.is_some() => {
                    notice = Some(error);
                    break;
                }
                Err(error) => return Err(error),
            };
            let kind = reply.kind;
            if matches!(kind, AuthorKind::Finish | AuthorKind::Question) {
                if let Ok(args) = reply.arguments() {
                    workflow::merge_requirements(
                        &mut turn.notes,
                        args.requirements,
                        generate.request.turn,
                    );
                }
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
            let args = match reply.arguments() {
                Ok(args) => args,
                Err(error) => {
                    context["last_result"] = json!({"error":error});
                    continue;
                }
            };
            let target = args
                .node
                .as_ref()
                .or(args.script.as_ref())
                .or(args.parameter.as_ref())
                .or(args.report.as_ref())
                .map(|name| clipped(name, 128).to_owned());
            if matches!(kind, AuthorKind::Draft | AuthorKind::Patch) {
                progress(app, generate, "workflowAgentChecking");
                let fallback = reply.message.clone();
                let mut args = args;
                let candidate = match kind {
                    AuthorKind::Draft if reply.requires_patch => Err("workflowAgentPatchRequired"),
                    AuthorKind::Draft => reply.complete_draft(&generate.request),
                    AuthorKind::Patch
                        if args.revision.as_deref() == Some(turn.revision.as_str()) =>
                    {
                        workflow::patch_draft(
                            &generate.request,
                            std::mem::take(&mut args.operations),
                        )
                    }
                    _ => Err("workflowAgentRevisionChanged"),
                };
                context["last_result"] = match candidate {
                    Ok(candidate) => {
                        let run = workflow::execution_changed(
                            generate.request.draft.as_ref(),
                            &candidate,
                        );
                        turn.select_sample(&candidate, &args);
                        workflow::merge_requirements(
                            &mut turn.notes,
                            args.requirements,
                            generate.request.turn,
                        );
                        let revision =
                            draft_revision(Some(&candidate), generate.profile.as_deref());
                        if revision != turn.revision {
                            turn.revision = revision;
                            turn.verification = "workflowAgentStructureChecked";
                            turn.verification_error = None;
                        }
                        generate.request.draft = Some(candidate);
                        turn.changed = true;
                        if !fallback.trim().is_empty() {
                            message = fallback;
                        }
                        if run {
                            self.preview(app, host, generate, turn, true).await
                        } else {
                            json!({"revision":turn.revision,"status":turn.verification})
                        }
                    }
                    Err(error) => json!({"error":error}),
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
                if let Some(draft) = &generate.request.draft {
                    turn.select_sample(draft, &args);
                }
                context["last_result"] = self.preview(app, host, generate, turn, false).await;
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
            "verification": if turn.changed || turn.trial.is_some() { Some(turn.verification) } else { None },
            "verification_error":turn.verification_error,
            "revision":turn.revision, "trial":turn.current_trial(),
        }))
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
        let trial = async {
            let candidate = generate.request.draft.as_ref().ok_or("workflowMissing")?;
            if !host.dependencies_ready(candidate) {
                return Err("workflowDependenciesNotPrepared");
            }
            let sample = turn
                .sample
                .as_ref()
                .filter(|sample| supports_sample(candidate, &sample.sample))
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
                session: generate.session.clone(),
                profile: generate.profile.clone(),
                source: None,
                workflow: candidate.clone(),
                sample: sample.sample.clone(),
                real_actions: false,
                author: Some(TrialMetadata {
                    request: generate.request_id.clone(),
                    revision: turn.revision.clone(),
                    sample: sample.id.clone(),
                    sample_source: sample.source,
                    expected: sample.expected.clone(),
                }),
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
                Some(id) => report["report"]["nodes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|node| node["id"] == id.as_str())
                    .ok_or("workflowMissing")?
                    .to_string(),
                None => report.to_string(),
            }
        } else {
            let draft = draft.ok_or("workflowMissing")?;
            if args.revision.as_deref().is_some_and(|revision| {
                revision != draft_revision(Some(draft), generate.profile.as_deref())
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

fn draft_revision(workflow: Option<&Workflow>, profile: Option<&str>) -> String {
    let bytes = serde_json::to_vec(&(workflow, profile)).expect("serializable workflow revision");
    URL_SAFE_NO_PAD.encode(Sha256::digest(bytes))
}

fn supports_sample(workflow: &Workflow, sample: &Sample) -> bool {
    workflow.input().is_some_and(|(_, modes)| {
        let accepts_vision = modes.contains(&Modality::Image) || modes.contains(&Modality::Video);
        (sample.text.is_none() || modes.contains(&Modality::Text))
            && (sample.audio.is_none() || modes.contains(&Modality::Audio))
            && (sample.vision.is_none() || accepts_vision)
            && (sample.text.is_some() || sample.audio.is_some() || sample.vision.is_some())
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
    fn preview_actions_share_the_limit_with_explicit_tool_actions() {
        let mut limits = Limits {
            actions: 3,
            trials: 0,
        };
        assert!(limits.take_trial(true));
        assert_eq!(limits.actions, 4);
        assert!(limits.take_trial(false));
        assert_eq!(limits.actions, 4);
        assert!(!limits.take_trial(false));
        limits = Limits {
            actions: TOOL_LIMIT,
            trials: 0,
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
    fn preserves_the_revision_until_the_draft_or_profile_changes() {
        let draft = workflow::default_polish(&Value::Null);
        let revision = draft_revision(Some(&draft), None);
        assert_eq!(draft_revision(Some(&draft.clone()), None), revision);
        assert_ne!(
            draft_revision(Some(&draft), Some("another-profile")),
            revision
        );
        let mut revised = draft;
        revised.name = "Meeting notes".into();
        assert_ne!(draft_revision(Some(&revised), None), revision);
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
