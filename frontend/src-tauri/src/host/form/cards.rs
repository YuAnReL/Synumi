//! Display-only formal runs keep their original form. Review and Apply never enter here.
use super::{check, desktop, launcher, Activity, Attachment, Data, Host, SavedWorkflow, STALE};
use crate::{host, review::valid_draft};
use serde_json::{json, Value};
use std::{path::Path, sync::Arc, time::Instant};
use tauri::{Manager, WebviewWindow};
use tokio::sync::oneshot;

pub(super) fn supported(item: &SavedWorkflow) -> bool {
    item.opens_form() && item.workflow.output() == Some(host::WorkflowOutput::Show)
}

#[derive(Default)]
pub(super) struct Cards {
    pub(super) running: Option<(String, oneshot::Sender<()>)>,
    // Retain only the latest successful input. Removing an attachment from the
    // working draft must not discard the bytes needed for Restore.
    last: Option<Snapshot>,
}

struct Snapshot {
    id: String,
    deadline: Instant,
    files: Vec<Arc<Attachment>>,
}

impl Cards {
    pub(super) fn snapshot(&self, id: &str) -> Result<&Vec<Arc<Attachment>>, &'static str> {
        self.last
            .as_ref()
            .filter(|result| result.id == id && !self.expired())
            .map(|result| &result.files)
            .ok_or(STALE)
    }

    pub(super) fn expired(&self) -> bool {
        self.last
            .as_ref()
            .is_some_and(|last| Instant::now() >= last.deadline)
    }

    pub(super) fn discard(&mut self, id: &str) -> Result<(), &'static str> {
        self.snapshot(id)?;
        self.last = None;
        Ok(())
    }

    pub(super) fn stop(&mut self, id: &str) -> Result<(), &'static str> {
        let (_, cancel) = self.running.take_if(|(run, _)| run == id).ok_or(STALE)?;
        let _ = cancel.send(());
        Ok(())
    }
}

pub(super) async fn run(
    activity: &Activity,
    window: &WebviewWindow,
    item: &SavedWorkflow,
    workspace: &Path,
    data: Data,
) -> Result<Value, &'static str> {
    let host = activity.app.state::<Host>();
    let store = host.workflows.as_ref().map_err(|error| *error)?;
    let module = host
        .module_host
        .as_ref()
        .map_err(|error| error.message_key())?;
    let epoch = desktop::focus_epoch();
    let started = Instant::now();
    let focused = || {
        started.elapsed() < host::LIFETIME
            && desktop::focus_epoch() == epoch
            && launcher::owns_foreground(window)
    };
    if !focused() || host.review.lock().unwrap().gate.job().is_some() {
        return Err(STALE);
    }
    let id = uuid::Uuid::new_v4().to_string();
    let (cancel, stopped) = oneshot::channel();
    {
        let mut active = host.form.0.lock().unwrap();
        let session = check(&host, &mut active, activity.id)?;
        session.pending = None;
        session.cards.running = Some((id.clone(), cancel));
    }
    let mut record = store.start_with_workspace(item, Some(workspace))?;
    // Only a host-generated UUID is interpolated. Contents travel in the scoped IPC reply.
    window
        .eval(format!(
            "window.dispatchEvent(new CustomEvent('form-running',{{detail:'{id}'}}))"
        ))
        .map_err(|_| STALE)?;
    let trace = record.directory.join("trace");
    let result = {
        let operation = module.run_workflow(
            &item.workflow,
            data,
            &record.workspace,
            &trace,
            item.profile.as_deref(),
            true,
        );
        tokio::pin!(operation, stopped);
        loop {
            if !focused() || check(&host, &mut host.form.0.lock().unwrap(), activity.id).is_err() {
                return Err(STALE);
            }
            tokio::select! {
                biased;
                _ = &mut stopped => return Ok(json!({"stopped":true})),
                response = &mut operation => break response,
                _ = tokio::time::sleep(host::POLL) => {}
            }
        }
    };
    if !focused() {
        return Err(STALE);
    }
    let mut active = host.form.0.lock().unwrap();
    let session = check(&host, &mut active, activity.id)?;
    // Stop can win the race between the last poll and publishing the result.
    if session.cards.running.take().is_none() {
        return Ok(json!({"stopped":true}));
    }
    let text = host::workflow_text(item, &mut record, result).map_err(|error| {
        record.failed(&item.workflow, error.message_key());
        error.message_key()
    })?;
    if !valid_draft(&text) {
        record.failed(&item.workflow, "workflowOperationFailed");
        return Err("workflowOperationFailed");
    }
    session.cards.last = Some(Snapshot {
        id: id.clone(),
        deadline: started + host::LIFETIME,
        files: session.attachments.clone(),
    });
    record.delivered("displayed");
    Ok(json!({"result":{"id":id,"text":text}}))
}

pub(super) async fn copy(
    window: WebviewWindow,
    id: u64,
    result: String,
    text: String,
) -> Result<Value, &'static str> {
    if !valid_draft(&text) || text.contains('\0') {
        return Err("workflowCopyFailed");
    }
    let (send, receive) = oneshot::channel();
    window
        .clone()
        .run_on_main_thread(move || {
            let host = window.state::<Host>();
            let current = launcher::owns_foreground(&window)
                && check(&host, &mut host.form.0.lock().unwrap(), id)
                    .and_then(|session| session.cards.snapshot(&result))
                    .is_ok();
            let reply = if !current {
                Err(STALE)
            } else if host::copy_workflow_sample(window.app_handle(), &text) {
                Ok(Value::Null)
            } else {
                Err("workflowCopyFailed")
            };
            let _ = send.send(reply);
        })
        .map_err(|_| STALE)?;
    receive.await.map_err(|_| STALE)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_is_single_use_and_never_targets_a_later_attempt() {
        let (cancel, mut stopped) = oneshot::channel();
        let mut cards = Cards {
            running: Some(("new".into(), cancel)),
            last: Some(Snapshot {
                id: "old".into(),
                deadline: Instant::now() + host::LIFETIME,
                files: vec![],
            }),
        };
        assert_eq!(cards.stop("old"), Err(STALE));
        assert!(stopped.try_recv().is_err());
        assert_eq!(cards.stop("new"), Ok(()));
        assert_eq!(stopped.try_recv(), Ok(()));
        assert_eq!(cards.stop("new"), Err(STALE));
        assert!(cards.snapshot("old").is_ok());
        assert!(cards.snapshot("new").is_err());
        assert!(cards.discard("new").is_err());
        assert!(cards.discard("old").is_ok());
        assert!(cards.snapshot("old").is_err());
    }

    #[test]
    fn expired_results_cannot_be_copied_or_restored() {
        let cards = Cards {
            last: Some(Snapshot {
                id: "old".into(),
                deadline: Instant::now(),
                files: vec![],
            }),
            ..Cards::default()
        };
        assert!(cards.expired());
        assert!(cards.snapshot("old").is_err());
    }
}
