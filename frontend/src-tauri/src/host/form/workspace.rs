//! Native input-window geometry and attachment staging. Paths never come from the renderer.
use super::{
    authorize_method, check, document_upload, stage, Activity, Attachment, Host, Session, STALE,
    WIDTH,
};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use synumi_refinement::modules::workflow::{self, FormMethod, InputRead, Modality};
use tauri::{DragDropEvent, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};

pub(super) const MAX_HEIGHT: f64 = 520.0;
const CAPACITY: usize = 8;
const LIMIT: &str = "workflowFormCapacity";
const INVALID: &str = "workflowInputFormInvalid";
const FILE_TYPE: &str = "workflowFormFileType";

// Use the same extension list for native dialogs and the drag target. UTF-8
// documents may also use other extensions, which the reader checks on drop.
const FORMATS: &[(Modality, &[&str])] = &[
    (
        Modality::Document,
        &[
            "pdf", "docx", "xlsx", "txt", "md", "csv", "tsv", "json", "xml", "html", "yaml", "yml",
            "log",
        ],
    ),
    (Modality::Image, &["png", "jpg", "jpeg", "webp", "gif"]),
    (Modality::Audio, &["mp3", "wav"]),
    (Modality::Video, &["mp4", "webm"]),
];

pub(super) fn extensions(allowed: &[Modality]) -> Vec<&'static str> {
    // A legacy raw-file field has no finite set of non-media extensions.
    if allowed.contains(&Modality::File) {
        return Vec::new();
    }
    FORMATS
        .iter()
        .filter(|(kind, _)| allowed.contains(kind))
        .flat_map(|(_, types)| types.iter().copied())
        .collect()
}

impl Session {
    pub(super) fn file_modalities(&self, requested: Option<Modality>) -> Vec<Modality> {
        self.fields
            .iter()
            .filter(|field| {
                field.methods.contains(&FormMethod::File)
                    && requested.is_none_or(|kind| field.modality == kind)
            })
            .map(|field| field.modality)
            .collect()
    }
}

pub(super) struct PendingDrop {
    token: String,
    paths: Vec<PathBuf>,
    created: Instant,
}

impl PendingDrop {
    fn take(pending: &mut Option<Self>, token: &str) -> Result<Vec<PathBuf>, &'static str> {
        let item = pending
            .as_ref()
            .filter(|item| item.token == token)
            .ok_or(STALE)?;
        if item.created.elapsed() > Duration::from_secs(5) {
            pending.take();
            return Err(STALE);
        }
        Ok(pending.take().unwrap().paths)
    }
}

pub(super) fn drag(window: &WebviewWindow, id: u64, event: &DragDropEvent) {
    // WebviewWindow receives drag events as WindowEvent. Never interpolate a path
    // or a file name into a script, nor grant the WebView filesystem permissions.
    let script = match event {
        DragDropEvent::Enter { paths, .. } => {
            let host = window.state::<Host>();
            let mut active = host.form.0.lock().unwrap();
            let Ok(session) = check(&host, &mut active, id) else {
                return;
            };
            let allowed = session.file_modalities(None);
            if allowed.is_empty() || session.busy {
                return;
            }
            // Give early feedback without reading any file before release.
            if paths
                .iter()
                .take(CAPACITY)
                .any(|p| route(p, &allowed).is_err())
            {
                "window.dispatchEvent(new CustomEvent('form-enter',{detail:false}))".into()
            } else {
                "window.dispatchEvent(new Event('form-enter'))".into()
            }
        }
        DragDropEvent::Leave => "window.dispatchEvent(new Event('form-leave'))".into(),
        DragDropEvent::Drop { paths, .. } => {
            let host = window.state::<Host>();
            let mut active = host.form.0.lock().unwrap();
            let Ok(session) = check(&host, &mut active, id) else {
                return;
            };
            let token = uuid::Uuid::new_v4().to_string();
            session.pending = None;
            if !session.busy
                && !host.recorder.active(window.label())
                && !session.file_modalities(None).is_empty()
            {
                session.pending = Some(PendingDrop {
                    token: token.clone(),
                    paths: paths.iter().take(CAPACITY + 1).cloned().collect(),
                    created: Instant::now(),
                });
                format!("window.dispatchEvent(new CustomEvent('form-drop',{{detail:'{token}'}}))")
            } else {
                "window.dispatchEvent(new Event('form-leave'))".into()
            }
        }
        _ => return,
    };
    let _ = window.eval(script);
}

pub(super) async fn consume_drop(
    window: &WebviewWindow,
    id: u64,
    token: &str,
) -> Result<Value, &'static str> {
    let host = window.state::<Host>();
    let paths = {
        let mut active = host.form.0.lock().unwrap();
        let session = check(&host, &mut active, id)?;
        let paths = PendingDrop::take(&mut session.pending, token)?;
        if session.busy || host.recorder.active(window.label()) {
            return Err("workflowFormBusy");
        }
        session.busy = true;
        paths
    };
    let activity = Activity {
        app: window.app_handle().clone(),
        id,
    };
    add_files(&activity, paths, None, None).await
}

pub(super) async fn add_files(
    activity: &Activity,
    paths: Vec<PathBuf>,
    requested: Option<Modality>,
    replace: Option<&str>,
) -> Result<Value, &'static str> {
    if paths.is_empty() || (replace.is_some() && paths.len() != 1) {
        return Err(INVALID);
    }
    let allowed = {
        let host = activity.app.state::<Host>();
        let mut active = host.form.0.lock().unwrap();
        let session = check(&host, &mut active, activity.id)?;
        if replace.is_none() && paths.len() + session.attachments.len() > CAPACITY {
            return Err(LIMIT);
        }
        session.file_modalities(requested)
    };
    // Commit the entire batch together. An invalid last file must not mutate
    // an earlier selection or leave invisible attachments behind.
    let kinds = paths
        .iter()
        .map(|path| route(path, &allowed))
        .collect::<Result<Vec<_>, _>>()?;
    let mut batch = Vec::new();
    for (path, kind) in paths.into_iter().zip(kinds) {
        batch.push(prepare(activity, path, kind).await?);
    }
    install(activity, batch, replace)
}

fn route(path: &Path, allowed: &[Modality]) -> Result<Modality, &'static str> {
    use Modality::*;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if let Some(&(kind, _)) = FORMATS
        .iter()
        .find(|(_, types)| types.contains(&ext.as_str()))
    {
        if allowed.contains(&kind) {
            return Ok(kind);
        }
        if kind != Document {
            return Err(FILE_TYPE);
        }
    }
    // Never let an unsupported media extension fall through to a raw file,
    // a UTF-8 document, or the only field in the form.
    const OTHER_MEDIA: &[&str] = &[
        "svg", "svgz", "bmp", "ico", "tif", "tiff", "avif", "heif", "heic", "jpe", "jfif", "apng",
        "psd", "jxl", "dng", "cr2", "nef", "arw", "m4a", "m4b", "aac", "aiff", "aif", "flac",
        "ogg", "oga", "opus", "wma", "amr", "mid", "midi", "weba", "wave", "caf", "mov", "mkv",
        "avi", "m4v", "wmv", "mpg", "mpeg", "3gp", "flv", "ogv",
    ];
    if OTHER_MEDIA.contains(&ext.as_str()) {
        return Err(FILE_TYPE);
    }
    [Document, File]
        .into_iter()
        .find(|kind| allowed.contains(kind))
        .ok_or(FILE_TYPE)
}

async fn prepare(
    activity: &Activity,
    path: PathBuf,
    kind: Modality,
) -> Result<Arc<Attachment>, &'static str> {
    authorize_method(activity, kind, FormMethod::File)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("workflowInvalidMedia")?
        .to_owned();
    if matches!(kind, Modality::File | Modality::Document) {
        let data =
            tauri::async_runtime::spawn_blocking(move || workflow::read_form_upload(&path, kind))
                .await
                .map_err(|_| "document_invalid")?
                .map_err(document_upload::upload_error)?;
        return stage(activity, kind, FormMethod::File, name, move |_| {
            Ok(InputRead::Found(data))
        })
        .await;
    }
    stage(activity, kind, FormMethod::File, name, move |workspace| {
        if !path.is_file() {
            return Err(workflow::InputFault::ReadFailed);
        }
        workflow::acquire_file(workspace, &path, kind)
    })
    .await
}

impl Attachment {
    pub(super) fn summary(&self) -> Value {
        json!({"id": self.id, "modality":self.modality, "name":self.name,
            "size":self.data.file.as_ref().map(|file| file.size()),
            "document": document_upload::input_summary(&self.data)})
    }
}

pub(super) fn install(
    activity: &Activity,
    batch: Vec<Arc<Attachment>>,
    replace: Option<&str>,
) -> Result<Value, &'static str> {
    let host = activity.app.state::<Host>();
    let mut active = host.form.0.lock().unwrap();
    let files = &mut check(&host, &mut active, activity.id)?.attachments;
    let mut reply = if batch.len() == 1 {
        batch[0].summary()
    } else {
        json!({"items": batch.iter().map(|file| file.summary()).collect::<Vec<_>>()})
    };
    if let Some(id) = replace {
        let [file] = batch.as_slice() else {
            return Err(INVALID);
        };
        let old = files
            .iter_mut()
            .find(|f| f.id == id && f.modality.field() == file.modality.field())
            .ok_or(STALE)?;
        reply["replacedId"] = json!(old.id);
        *old = file.clone();
    } else {
        if files.len() + batch.len() > CAPACITY {
            return Err(LIMIT);
        }
        files.extend(batch);
    }
    Ok(reply)
}

pub(super) fn check_slots(kinds: impl Iterator<Item = Modality>) -> Result<(), &'static str> {
    let mut seen = HashSet::new();
    for kind in kinds {
        if kind != Modality::Document && !seen.insert(kind.field()) {
            return Err("workflowFormConflict");
        }
    }
    Ok(())
}

pub(super) fn resize(window: &WebviewWindow, height: u32) -> Result<(), &'static str> {
    let size = window.inner_size().map_err(|_| STALE)?;
    let new_height =
        (f64::from(height).clamp(54.0, MAX_HEIGHT) * f64::from(size.width) / WIDTH).ceil() as u32;
    if size.height == new_height {
        return Ok(());
    }
    let pos = window.outer_position().map_err(|_| STALE)?;
    let mut y = pos.y + size.height as i32 - new_height as i32;
    if let Some(monitor) = window.current_monitor().map_err(|_| STALE)? {
        let area = monitor.work_area();
        y = y.clamp(
            area.position.y,
            area.position.y + area.size.height.saturating_sub(new_height) as i32,
        );
    }
    window
        .set_size(PhysicalSize::new(size.width, new_height))
        .map_err(|_| STALE)?;
    window
        .set_position(PhysicalPosition::new(pos.x, y))
        .map_err(|_| STALE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Modality::*;

    #[test]
    fn only_a_current_native_drop_can_grant_paths_once() {
        let mut pending = Some(PendingDrop {
            token: "current".into(),
            paths: vec![PathBuf::from("sample.txt")],
            created: Instant::now(),
        });
        assert!(PendingDrop::take(&mut pending, "old").is_err());
        assert_eq!(PendingDrop::take(&mut pending, "current").unwrap().len(), 1);
        assert!(PendingDrop::take(&mut pending, "current").is_err());
        let mut expired = Some(PendingDrop {
            token: "expired".into(),
            paths: vec![],
            created: Instant::now() - Duration::from_secs(6),
        });
        assert!(PendingDrop::take(&mut expired, "expired").is_err());
        assert!(serde_json::from_value::<super::super::FormAction>(
            json!({"kind":"drop","token":"fake","paths":["sample.txt"]})
        )
        .is_err());
    }

    #[test]
    fn picker_and_drop_reject_media_outside_the_selected_file_fields() {
        for (kind, ext) in [(Image, "jpg"), (Audio, "wav"), (Video, "mp4")] {
            let path = PathBuf::from(format!("sample.{ext}"));
            assert!(extensions(&[kind]).contains(&ext));
            assert_eq!(route(&path, &[kind, Document]), Ok(kind));
            for allowed in [vec![Document], vec![File], vec![Image, Audio, Video, File]] {
                let others = allowed
                    .into_iter()
                    .filter(|&k| k != kind)
                    .collect::<Vec<_>>();
                assert!(!extensions(&others).contains(&ext));
                assert_eq!(route(&path, &others), Err(FILE_TYPE));
            }
        }
        for ext in ["M4A", "mov", "svg", "HEIC", "flac"] {
            assert_eq!(
                route(Path::new(&format!("x.{ext}")), &[File]),
                Err(FILE_TYPE)
            );
        }
        assert_eq!(route(Path::new("notes.md"), &[Document]), Ok(Document));
        assert_eq!(route(Path::new("data.csv"), &[File]), Ok(File));
        assert_eq!(route(Path::new("x.bin"), &[File]), Ok(File));
        assert_eq!(route(Path::new("x.wav"), &[Image]), Err(FILE_TYPE));
        assert_eq!(extensions(&[Audio]), ["mp3", "wav"]);
    }

    #[test]
    fn uses_declared_file_routes_and_never_overwrites_a_slot_on_submit() {
        assert_eq!(route(Path::new("x.PNG"), &[Image, File]), Ok(Image));
        assert_eq!(route(Path::new("x.png"), &[File]), Err(FILE_TYPE));
        assert_eq!(route(Path::new("x.XLSX"), &[Audio, Document]), Ok(Document));
        assert!(route(Path::new("x.pdf"), &[Image, Audio]).is_err());
        assert!(route(Path::new("x.png"), &[]).is_err());
        assert!(check_slots([Document, Audio, Image].into_iter()).is_ok());
        assert!(check_slots([Document, Audio, Document, Video].into_iter()).is_ok());
        assert!(check_slots([Document, Audio, Audio].into_iter()).is_err());
        assert!(check_slots([Video, Document, Video].into_iter()).is_err());
        assert!(check_slots([File, File].into_iter()).is_err());
        assert!(check_slots([Image, Video].into_iter()).is_err());
    }
}
