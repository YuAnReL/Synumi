//! Display-only formal runs keep their original form. Review and Apply never enter here.
use super::{check, desktop, launcher, Activity, Attachment, Data, Host, SavedWorkflow, STALE};
use crate::{host, review::valid_draft};
use base64::{engine::general_purpose::STANDARD, Engine};
use image::{ImageFormat, ImageReader, Limits};
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, Cursor, Write},
    path::Path,
    sync::Arc,
    time::Instant,
};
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
    images: Arc<Images>,
}

type Images = Vec<(String, Vec<u8>)>;
const SAVE_FAILED: &str = "workflowResultSaveFailed";
const INVALID: &str = "workflowResultImagesInvalid";

impl Cards {
    fn result(&self, id: &str) -> Result<&Snapshot, &'static str> {
        self.last
            .as_ref()
            .filter(|result| result.id == id && !self.expired())
            .ok_or(STALE)
    }

    pub(super) fn snapshot(&self, id: &str) -> Result<&Vec<Arc<Attachment>>, &'static str> {
        Ok(&self.result(id)?.files)
    }

    fn images(&self, id: &str, index: Option<usize>) -> Result<Arc<Images>, &'static str> {
        let images = &self.result(id)?.images;
        if images.is_empty() || index.is_some_and(|i| i >= images.len()) {
            return Err(STALE);
        }
        Ok(images.clone())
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
    let (result, images, previews) = {
        let operation = async {
            let mut result = module
                .run_workflow(
                    &item.workflow,
                    data,
                    &record.workspace,
                    &trace,
                    item.profile.as_deref(),
                    item.max_output_tokens,
                    &item.node_efforts,
                    true,
                )
                .await;
            let images = Arc::new(std::mem::take(&mut result.images));
            let previews = if images.is_empty() {
                Ok(Vec::new())
            } else {
                let source = images.clone();
                tauri::async_runtime::spawn_blocking(move || thumbnails(&source))
                    .await
                    .unwrap_or(Err(INVALID))
            };
            (result, images, previews)
        };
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
    let previews = previews.inspect_err(|error| record.failed(&item.workflow, error))?;
    session.cards.last = Some(Snapshot {
        id: id.clone(),
        deadline: started + host::LIFETIME,
        files: session.attachments.clone(),
        images,
    });
    record.delivered("displayed");
    Ok(json!({"result":{"id":id,"text":text,"files":previews}}))
}

fn thumbnails(images: &Images) -> Result<Vec<Value>, &'static str> {
    let mut pixels = 32_000_000u64;
    let mut files = Vec::new();
    for (name, bytes) in images {
        let reader = || ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
        let (width, height) = reader().into_dimensions().map_err(|_| INVALID)?;
        pixels = pixels
            .checked_sub(u64::from(width) * u64::from(height))
            .ok_or(INVALID)?;
        let mut limits = Limits::default();
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        limits.max_alloc = Some(96 * 1024 * 1024);
        let mut decoder = reader();
        decoder.limits(limits);
        let decoded = decoder.decode().map_err(|_| INVALID)?;
        let mut preview = Cursor::new(Vec::new());
        decoded
            .thumbnail(256, 160)
            .write_to(&mut preview, ImageFormat::Png)
            .map_err(|_| INVALID)?;
        files.push(json!({"name":name, "modality":"image", "preview":STANDARD.encode(preview.into_inner())}));
    }
    Ok(files)
}

// The renderer supplies only a result ID and optional index. The dialog owns
// the destination. Revalidate the form, revision and expiry after it returns.
pub(super) async fn save(
    window: &WebviewWindow,
    id: u64,
    result: &str,
    index: Option<usize>,
) -> Result<Value, &'static str> {
    let host = window.state::<Host>();
    let current = || {
        let mut active = host.form.0.lock().unwrap();
        check(&host, &mut active, id)?.cards.images(result, index)
    };
    let images = current()?;
    let name = index.map(|i| images[i].0.clone());
    let Some(path) = host::screenshot::choose_save_path(window, name)
        .await
        .map_err(|_| SAVE_FAILED)?
    else {
        return Ok(Value::Null);
    };
    if !Arc::ptr_eq(&images, &current()?) {
        return Err(STALE);
    }
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(i) = index {
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
            {
                return Err(SAVE_FAILED);
            }
            fs::write(path, &images[i].1).map_err(|_| SAVE_FAILED)?;
            Ok(json!(1))
        } else {
            let mut saved = 0;
            for (name, bytes) in images.iter() {
                if save_new(&path, name, bytes).is_err() {
                    return Err(if saved == 0 {
                        SAVE_FAILED
                    } else {
                        "workflowResultSavePartial"
                    });
                }
                saved += 1;
            }
            Ok(json!(saved))
        }
    })
    .await
    .map_err(|_| SAVE_FAILED)?
}

fn save_new(folder: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    if Path::new(name).file_name() != Some(std::ffi::OsStr::new(name)) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let stem = Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or(io::ErrorKind::InvalidInput)?;
    for n in 0..1000 {
        let path = if n == 0 {
            folder.join(name)
        } else {
            folder.join(format!("{stem} ({n}).png"))
        };
        match fs::File::create_new(&path) {
            Ok(mut file) => return file.write_all(bytes),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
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
    fn image_delivery_is_scoped_to_the_current_result_and_keeps_original_pngs() {
        let mut png = Cursor::new(Vec::new());
        image::RgbaImage::new(401, 200)
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        let bytes = png.into_inner();
        let images = Arc::new(vec![("one.png".to_owned(), bytes.clone())]);
        let preview = thumbnails(&images).unwrap();
        let decoded = STANDARD
            .decode(preview[0]["preview"].as_str().unwrap())
            .unwrap();
        assert!(image::load_from_memory(&decoded).unwrap().width() <= 256);
        assert_ne!(decoded, bytes);
        assert_eq!(
            thumbnails(&vec![("bad.png".into(), bytes[..8].to_vec())]),
            Err(INVALID)
        );
        let mut cards = Cards {
            last: Some(Snapshot {
                id: "latest".into(),
                deadline: Instant::now() + host::LIFETIME,
                files: vec![],
                images,
            }),
            ..Cards::default()
        };
        assert_eq!(cards.images("old", None), Err(STALE));
        assert_eq!(cards.images("latest", Some(1)), Err(STALE));
        assert_eq!(cards.images("latest", Some(0)).unwrap()[0].1, bytes);
        let folder = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("one.png"), b"keep").unwrap();
        for (name, data) in cards.images("latest", None).unwrap().iter() {
            save_new(&folder, name, data).unwrap();
        }
        assert!(save_new(&folder, "../outside.png", &bytes).is_err());
        assert_eq!(fs::read(folder.join("one.png")).unwrap(), b"keep");
        assert_eq!(fs::read(folder.join("one (1).png")).unwrap(), bytes);
        fs::remove_dir_all(folder).unwrap();
        cards.discard("latest").unwrap();
        assert_eq!(cards.images("latest", None), Err(STALE));
    }

    #[test]
    fn stop_is_single_use_and_never_targets_a_later_attempt() {
        let (cancel, mut stopped) = oneshot::channel();
        let mut cards = Cards {
            running: Some(("new".into(), cancel)),
            last: Some(Snapshot {
                id: "old".into(),
                deadline: Instant::now() + host::LIFETIME,
                files: vec![],
                images: Arc::default(),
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
                images: Arc::default(),
            }),
            ..Cards::default()
        };
        assert!(cards.expired());
        assert_eq!(cards.images("old", None), Err(STALE));
        assert!(cards.snapshot("old").is_err());
    }
}
