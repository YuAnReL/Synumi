use super::*;
use std::cell::RefCell;
use std::collections::VecDeque;
use uuid::Uuid;

struct ScriptedAuthor {
    replies: RefCell<VecDeque<&'static str>>,
    outcomes: RefCell<VecDeque<&'static str>>,
    contexts: RefCell<Vec<Value>>,
}

fn graph(instructions: &str) -> Value {
    json!({"version":6,"name":"Notes","nodes":[
        {"id":"start","name":"Notes","type":"input","mode":"interactive","modalities":["text"],
         "fields":[{"modality":"text","methods":["typing"],"required":true,"label":"Notes"}]},
        {"id":"process","name":"Summarize","type":"llm","modalities":["text"],"instructions":instructions},
        {"id":"end","name":"Show","type":"output","action":"show"}
    ],"routes":[{"from":"start","to":"process"},{"from":"process","to":"end"}],
    "wires":[{"from":"start","to":"process","field":"text"},{"from":"process","to":"end","field":"text"}]})
}

impl AuthorRuntime for ScriptedAuthor {
    fn progress(&self, _: &Generate, _: &'static str) {}
    fn dependencies_ready(&self, _: &Workflow) -> bool {
        true
    }

    async fn author(
        &self,
        generate: &Generate,
        _: &Requirements,
        context: &Value,
        _: &mut workflow::AuthorDiagnostics,
    ) -> Result<workflow::AuthorAction, AuthorError<&'static str>> {
        self.contexts.borrow_mut().push(context.clone());
        let next = self
            .replies
            .borrow_mut()
            .pop_front()
            .expect("unexpected author request");
        let revision = context["state"]["revision"].as_str().unwrap();
        let (kind, args) = match next {
            "read" => ("read_workflow", json!({"node":"process"})),
            "stale" => ("patch", json!({"revision":"old","operations":[]})),
            "fix" | "retry" | "last" => (
                "patch",
                json!({"revision":revision,
                "operations":[{"op":"set_node","node":graph(next)["nodes"][1]}]}),
            ),
            _ => (next, json!({})),
        };
        let reply: workflow::AuthorReply = serde_json::from_value(json!({
            "kind":kind,"message":next,"arguments":args.to_string(),"scripts":[],
            "definition":if kind == "draft" {graph("summarize").to_string()} else {String::new()}
        }))
        .unwrap();
        reply
            .checked(&generate.request, Some(revision))
            .map_err(|mut issue| {
                issue.action = Some(AuthorKind::Patch);
                AuthorError::Invalid(issue)
            })
    }

    async fn debug(&self, _: &Workflows, run: DebugRun) -> Result<Value, &'static str> {
        assert!(!run.real_actions);
        assert_eq!(run.sample.text.as_deref(), Some("notes"));
        let case = run.test_case.unwrap();
        let meta = run.author.unwrap();
        let outcome = self
            .outcomes
            .borrow_mut()
            .pop_front()
            .expect("unexpected execution");
        let mut record = json!({"id":Uuid::new_v4().to_string(), "revision":meta.revision,
            "request_id":meta.request,"sample_id":case.id,"test_case":case.snapshot(),
            "result":"done","report":{"delivery":"displayed","error":null,"nodes":[]}});
        match outcome {
            "passed" => {}
            "failed" => record["report"]["error"] = json!("workflowProgramFailed"),
            "partial" => record["report"]["delivery"] = json!("preview"),
            "stale" => record["revision"] = json!("older"),
            "other_sample" => record["sample_id"] = json!("another"),
            "other_request" => record["request_id"] = json!("another"),
            "mismatch" => record["expectation_matched"] = json!(false),
            _ => panic!("unknown outcome"),
        }
        Ok(record)
    }
}

async fn replay(actions: &[&'static str], outcomes: &[&'static str]) -> (Value, Vec<Value>) {
    let runtime = ScriptedAuthor {
        replies: RefCell::new(actions.iter().copied().collect()),
        outcomes: RefCell::new(outcomes.iter().copied().collect()),
        contexts: RefCell::new(Vec::new()),
    };
    let directory = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let store = Workflows::load(&directory, String::new(), Value::Null).unwrap();
    let mut request = json!({"session":Uuid::new_v4().to_string(),"request_id":Uuid::new_v4().to_string(),
        "request":{"turn":1,"instruction":"Check my notes"},"sample":{"text":"notes"}});
    if actions[0] != "draft" {
        request["request"]["draft"] = graph("baseline");
    }
    let result = store
        .generate_with(&runtime, serde_json::from_value(request).unwrap())
        .await;
    fs::remove_dir_all(directory).unwrap();
    assert!(runtime.replies.borrow().is_empty(), "premature completion");
    assert!(runtime.outcomes.borrow().is_empty(), "missing execution");
    (result.unwrap(), runtime.contexts.into_inner())
}

#[test]
fn required_input_changes_are_reported_without_rejecting_optional_fields() {
    let before = graph("baseline");
    let mut after = before.clone();
    after["nodes"][0]["fields"][0]["required"] = json!(false);
    let draft: Workflow = serde_json::from_value(before).unwrap();
    let candidate: Workflow = serde_json::from_value(after).unwrap();
    candidate.validate().unwrap();
    let event = history::change(Some(&draft), &candidate, "r1", "r2", false);
    assert_eq!(event["required_input_change"], json!({"removed":["text"],"added":[]}));
    assert_eq!(event["status"], "applied");
    assert_eq!(draft.required_input_modalities(), [Modality::Text]);
    assert!(history::change(Some(&draft), &draft, "r1", "r1", false)
        .get("required_input_change").is_none());
}

#[tokio::test]
async fn successful_preview_returns_without_a_finish_request() {
    for action in ["draft", "debug_workflow"] {
        let (result, calls) = replay(&[action], &["passed"]).await;
        assert_eq!(calls.len(), 1);
        assert_eq!(result["verification"], "workflowAgentPreviewPassed");
        assert_eq!(result["trial"]["revision"], result["revision"]);
        assert!(result["notice"].is_null());
        assert_eq!(result["draft"].is_object(), action == "draft");
    }
}

#[tokio::test]
async fn reads_and_a_rejected_patch_leave_the_repair_and_its_preview_available() {
    let (result, calls) = replay(
        &["draft", "read", "read", "stale", "fix", "retry"],
        &["failed", "mismatch", "passed"],
    )
    .await;
    let state = &calls[4]["state"];
    assert_eq!(state["reads_remaining"], 4);
    assert_eq!(state["repairs_remaining"], 1);
    assert_eq!(state["edits_remaining"], 2);
    assert_eq!(state["trial_runs_remaining"], 2);
    assert_eq!(
        calls[4]["validation_error"]["code"],
        "workflowAgentRevisionChanged"
    );
    assert_eq!(calls[5]["state"]["trial_runs_remaining"], 1);
    assert_eq!(result["verification"], "workflowAgentPreviewPassed");
    assert_eq!(result["draft"]["nodes"][1]["instructions"], "retry");
    assert_eq!(result["trial"]["revision"], result["revision"]);
    assert!(result["verification_error"].is_null());
}

#[tokio::test]
async fn partial_failed_or_stale_previews_cannot_end_the_turn_as_success() {
    for outcome in [
        "partial",
        "mismatch",
        "failed",
        "stale",
        "other_sample",
        "other_request",
    ] {
        let (result, _) = replay(&["draft", "finish"], &[outcome]).await;
        assert_eq!(result["message"], "finish");
        assert_ne!(result["verification"], "workflowAgentPreviewPassed");
        if matches!(outcome, "stale" | "other_sample" | "other_request") {
            assert!(result["trial"].is_null());
            assert!(result["verification_error"].is_string());
        }
    }
    let (result, _) = replay(&["stale", "debug_workflow", "finish"], &["passed"]).await;
    assert_eq!(result["notice"], "workflowAgentRevisionChanged");
}

#[tokio::test]
async fn exhausted_reads_allow_a_different_action_and_its_preview() {
    let (result, calls) = replay(
        &[
            "read", "read", "read", "read", "read", "read", "read", "fix",
        ],
        &["passed"],
    )
    .await;
    let context = calls.last().unwrap();
    assert_eq!(context["state"]["reads_remaining"], 0);
    assert_eq!(context["state"]["edits_remaining"], 3);
    assert_eq!(context["last_result"]["error"], "workflowAgentReadLimit");
    assert_eq!(result["verification"], "workflowAgentPreviewPassed");
    assert!(result["notice"].is_null());
}

#[tokio::test]
async fn cached_debug_reuses_the_report_and_cannot_loop_forever() {
    let (result, calls) = replay(
        &[
            "draft",
            "debug_workflow",
            "debug_workflow",
            "debug_workflow",
            "debug_workflow",
            "debug_workflow",
        ],
        &["failed"],
    )
    .await;
    assert_eq!(calls.last().unwrap()["state"]["trial_runs_remaining"], 2);
    assert_eq!(result["notice"], "workflowAgentDebugLimit");
}

#[tokio::test]
async fn exhausted_preview_budget_does_not_discard_the_last_valid_edit() {
    let (result, calls) = replay(
        &["debug_workflow", "fix", "retry", "last", "finish"],
        &["failed", "failed", "failed"],
    )
    .await;
    assert_eq!(calls[3]["state"]["edits_remaining"], 1);
    assert_eq!(calls[3]["state"]["trial_runs_remaining"], 0);
    assert_eq!(result["verification"], "workflowAgentStructureChecked");
    assert_eq!(result["verification_error"], "workflowAgentTrialLimit");
    assert_eq!(result["draft"]["nodes"][1]["instructions"], "last");
    assert!(result["trial"].is_null());
}
