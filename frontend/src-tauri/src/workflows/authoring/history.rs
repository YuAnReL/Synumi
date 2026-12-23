use super::{clipped, draft_revision, workflow, Generate, Workflow};
use serde_json::{json, Value};
use std::collections::{BTreeSet, VecDeque};

const ENTRY_LIMIT: usize = 32;
const HISTORY_BYTES: usize = 64 * 1024;

#[derive(Clone, Default)]
pub(super) struct History {
    next: u64,
    entries: VecDeque<Value>,
    bytes: usize,
    expired_through: u64,
    pub(super) baseline: Option<String>,
}

impl History {
    pub(super) fn record(&mut self, turn: u64, mut event: Value) {
        if let Some(last) = self.entries.back_mut() {
            if event["status"] == "rejected"
                && last["turn"] == turn
                && last["status"] == event["status"]
                && last["base"] == event["base"]
                && last["issue"] == event["issue"]
            {
                self.bytes -= last.to_string().len();
                last["count"] = json!(last["count"].as_u64().unwrap_or(1) + 1);
                last["request"] = event["request"].take();
                self.bytes += last.to_string().len();
                self.trim();
                return;
            }
        }
        self.next += 1;
        event["seq"] = json!(self.next);
        event["turn"] = json!(turn);
        event["change_id"] = json!(uuid::Uuid::new_v4().to_string());
        self.bytes += event.to_string().len();
        self.entries.push_back(event);
        self.trim();
    }

    fn trim(&mut self) {
        while self.entries.len() > ENTRY_LIMIT || self.bytes > HISTORY_BYTES {
            let removed = self.entries.pop_front().unwrap();
            self.bytes -= removed.to_string().len();
            self.expired_through = removed["seq"].as_u64().unwrap();
        }
    }

    pub(super) fn read(&self, id: &str) -> Option<&Value> {
        self.entries.iter().find(|e| e["change_id"] == id)
    }

    pub(super) fn snapshot(&self) -> Value {
        // Preserve the last accepted change and rejection across intervening reads.
        let latest = |kind: &str| self.entries.iter().rposition(|e| e["status"] == kind);
        let important = [latest("applied"), latest("rejected"), latest("incomplete")];
        let mut recent = Vec::new();
        let mut earlier = Vec::new();
        for (i, e) in self.entries.iter().enumerate() {
            if important.contains(&Some(i)) || i + 3 >= self.entries.len() {
                recent.push(e);
            } else {
                earlier
                    .push(json!({"seq":e["seq"],"change_id":e["change_id"],"status":e["status"]}));
            }
        }
        json!({"changes":recent,"history":{"scope":"current_session","expired_through":self.expired_through,
            "earlier":earlier,"previous_sessions_available":false}})
    }

    pub(super) fn local(&mut self, request: &Generate, current: &str) {
        if self.baseline.as_deref() == Some(current) {
            return;
        }
        if let (Some(rename), Some(draft)) = (&request.local_rename, &request.request.draft) {
            let mut before = draft.clone();
            before.name.clone_from(&rename.previous_name);
            let from = draft_revision(
                Some(&before),
                request.profile.as_deref(),
                request.max_output_tokens,
                &request.node_efforts,
            );
            if before.validate().is_ok()
                && before.name != draft.name
                && rename.revision.as_ref().is_none_or(|r| r == &from)
                && self.baseline.as_ref().is_none_or(|r| r == &from)
            {
                self.record(
                    request.request.turn,
                    json!({"status":"applied","source":"local",
                    "field":"name","before":before.name,"after":draft.name,"from":from,"to":current,
                    "execution_changed":false}),
                );
                return;
            }
        }
        if self.baseline.is_some() {
            self.record(
                request.request.turn,
                json!({"status":"baseline_changed","from":self.baseline,
                "to":current,"source":"editor"}),
            );
        }
    }
}

pub(super) fn change(
    before: Option<&Workflow>,
    after: &Workflow,
    from: &str,
    to: &str,
    launch_changed: bool,
) -> Value {
    let mut event = json!({"source":"agent","from":from,"to":to,"launch_changed":launch_changed,
        "execution_changed":launch_changed || workflow::execution_changed(before,after),
        "status":if from == to && !launch_changed {"unchanged"} else {"applied"}});
    let Some(before) = before else {
        event["field"] = json!("initial_draft");
        return event;
    };
    let mut diff = Vec::new();
    let old = before.required_input_modalities();
    let new = after.required_input_modalities();
    let removed = old.iter().filter(|m| !new.contains(m)).collect::<Vec<_>>();
    let added = new.iter().filter(|m| !old.contains(m)).collect::<Vec<_>>();
    if !removed.is_empty() || !added.is_empty() {
        event["required_input_change"] = json!({"removed":removed,"added":added});
    }
    if before.name != after.name {
        diff.push(json!({"field":"name","before":before.name,"after":after.name}));
    }
    for path in before
        .scripts
        .keys()
        .chain(after.scripts.keys())
        .collect::<BTreeSet<_>>()
    {
        let old = before.scripts.get(path);
        let new = after.scripts.get(path);
        if old != new {
            let a = old.map(String::as_str).unwrap_or_default();
            let b = new.map(String::as_str).unwrap_or_default();
            let n = a
                .split_inclusive('\n')
                .zip(b.split_inclusive('\n'))
                .take_while(|(a, b)| a == b)
                .count();
            if event["script"].is_null() {
                event["script"] = json!(path);
            }
            diff.push(
                json!({"field":"script","script":path,"first_changed_line":n+1,
                "before_bytes":a.len(),"after_bytes":b.len(),
                "before":a.lines().nth(n).map(|l|clipped(l,128)),
                "after":b.lines().nth(n).map(|l|clipped(l,128))}),
            );
        }
    }
    for id in before
        .nodes
        .iter()
        .chain(&after.nodes)
        .map(|n| &n.id)
        .collect::<BTreeSet<_>>()
    {
        let a = before.nodes.iter().find(|n| &n.id == id);
        let b = after.nodes.iter().find(|n| &n.id == id);
        let av = json!(a);
        let bv = json!(b);
        if av != bv {
            if event["node"].is_null() {
                event["node"] = json!(id);
            }
            let fields = av
                .as_object()
                .into_iter()
                .chain(bv.as_object())
                .flat_map(|m| m.keys())
                .filter(|k| av[*k] != bv[*k])
                .collect::<BTreeSet<_>>();
            diff.push(json!({"node":id,"fields":fields,"added":a.is_none(),"removed":b.is_none()}));
        }
    }
    for (field, a, b) in [
        ("routes", json!(before.routes), json!(after.routes)),
        ("wires", json!(before.wires), json!(after.wires)),
    ] {
        let old = a.as_array().unwrap();
        let new = b.as_array().unwrap();
        let mut removed = old
            .iter()
            .filter(|v| !new.contains(v))
            .take(9)
            .collect::<Vec<_>>();
        let mut added = new
            .iter()
            .filter(|v| !old.contains(v))
            .take(9)
            .collect::<Vec<_>>();
        if !removed.is_empty() || !added.is_empty() {
            let truncated = added.len() > 8 || removed.len() > 8;
            added.truncate(8);
            removed.truncate(8);
            diff.push(json!({"field":field,"added":added,"removed":removed,"truncated":truncated}));
        }
    }
    for key in before
        .parameters
        .keys()
        .chain(after.parameters.keys())
        .collect::<BTreeSet<_>>()
    {
        if json!(before.parameters.get(key)) != json!(after.parameters.get(key)) {
            diff.push(json!({"field":"parameter","name":key}));
        }
    }
    if json!(before.dependencies) != json!(after.dependencies) {
        diff.push(json!({"field":"dependencies"}));
    }
    event["diff_truncated"] = json!(diff.len() > 8);
    diff.truncate(8);
    event["diff"] = json!(diff);
    event
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_is_bounded_and_references_are_session_local() {
        let mut h = History::default();
        for _ in 0..3 {
            h.record(
                1,
                json!({"status":"rejected","issue":{"path":"scripts"},"base":"r4"}),
            );
        }
        let snapshot = h.snapshot();
        let event = &snapshot["changes"][0];
        let id = event["change_id"].as_str().unwrap();
        assert_eq!(h.read(id).unwrap()["count"], 3);
        assert!(History::default().read(id).is_none());
        for i in 2..40 {
            h.record(i, json!({"status":"read","revision":"r4"}));
        }
        assert!(h.read(id).is_none());
        assert_eq!(h.entries.len(), 32);
        assert_eq!(h.expired_through, 7);
        h.record(40, json!({"status":"read","data":"x".repeat(65000)}));
        assert!(h.bytes <= HISTORY_BYTES);
    }

    #[test]
    fn local_rename_requires_a_matching_baseline_and_keeps_frozen_definition() {
        let old = workflow::default_polish(&Value::Null);
        let mut draft = old.clone();
        draft.name = "New title".into();
        let mut generate:Generate=serde_json::from_value(json!({
            "session":"s","request_id":"r","request":{"turn":1,"instruction":"review","draft":draft},
            "local_rename":{"previous_name":old.name}
        })).unwrap();
        let mut history = History::default();
        let current = draft_revision(Some(&draft), None, generate.max_output_tokens, &generate.node_efforts);
        history.local(&generate, &current);
        let first = history.snapshot();
        assert_eq!(first["changes"][0]["source"], "local");
        assert_eq!(first["changes"][0]["execution_changed"], false);
        assert_eq!(first["changes"][0]["before"], old.name);
        history.baseline = Some("stale".into());
        generate.local_rename.as_mut().unwrap().revision = Some("stale".into());
        history.local(&generate, &current);
        assert_eq!(
            history.snapshot()["changes"][1]["status"],
            "baseline_changed"
        );
        assert_ne!(old.name, draft.name);
    }

    #[test]
    fn accepted_changes_compare_real_versions() {
        let old = workflow::default_polish(&Value::Null);
        let mut new = old.clone();
        new.name = "Rename".into();
        let rename = change(Some(&old), &new, "a", "b", false);
        assert_eq!(rename["execution_changed"], false);
        assert_eq!(rename["diff"][0]["before"], old.name);
        let (path, script) = new.scripts.iter_mut().next().unwrap();
        let file = path.clone();
        script.insert_str(0, "// edit\n");
        let delta = change(Some(&old), &new, "a", "c", false);
        assert_eq!(delta["execution_changed"], true);
        assert_eq!(delta["script"], file);
        assert_eq!(delta["diff"][1]["first_changed_line"], 1);
    }
}
