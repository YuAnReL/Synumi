#[cfg_attr(target_os = "macos", path = "macos_clipboard.rs")]
pub(crate) mod clipboard;
mod draft_range;

use self::{
    clipboard::{ReadError, ReadSource},
    draft_range::Checkpoint,
};
use crate::{
    failure::Failure,
    platform_input::{Capture, Connector, Error as InputError, Identity},
    review::valid_draft,
};
use std::{
    future::Future,
    ops::Range,
    sync::{Arc, Mutex},
    time::Duration,
};

const MAX_CHECKPOINTS: usize = 32;

#[derive(Clone)]
pub enum Draft {
    Input(Snapshot),
    Clipboard { text: String, origin: isize },
}

impl Draft {
    pub fn text(&self) -> &str {
        match self {
            Self::Input(snapshot) => &snapshot.text,
            Self::Clipboard { text, .. } => text,
        }
    }

    pub fn input(&self) -> Option<&Snapshot> {
        match self {
            Self::Input(snapshot) => Some(snapshot),
            Self::Clipboard { .. } => None,
        }
    }

    pub fn origin(&self) -> isize {
        match self {
            Self::Input(snapshot) => snapshot.origin,
            Self::Clipboard { origin, .. } => *origin,
        }
    }
}

#[derive(Clone)]
pub struct Snapshot {
    pub(super) capture: Arc<Capture>,
    pub(super) range: Range<usize>,
    pub text: String,
    pub copy_only: bool,
    pub origin: isize,
    pub bounds: Option<(f64, f64, f64)>,
}

pub struct TextInput {
    pub(super) connector: Connector,
    checkpoints: Mutex<Vec<(Identity, Checkpoint)>>,
}

impl TextInput {
    pub fn new() -> Result<Self, Failure> {
        #[cfg(windows)]
        let connector = Connector::new().map_err(|_| Failure::Setup)?;
        #[cfg(target_os = "macos")]
        let connector = Connector::default();
        Ok(Self {
            connector,
            checkpoints: Mutex::new(Vec::new()),
        })
    }

    pub async fn capture(&self, original: isize) -> Result<Option<Snapshot>, Failure> {
        self.capture_range(original, false).await
    }

    pub async fn capture_range(&self, original: isize, selected_only: bool) -> Result<Option<Snapshot>, Failure> {
        Ok(self.read_capture(original).await?.and_then(|capture| self.snapshot(&capture, selected_only)))
    }

    pub async fn capture_ranges(&self, original: isize) -> Result<(Option<Snapshot>, Option<Snapshot>), Failure> {
        Ok(self.read_capture(original).await?.map_or((None, None), |capture| {
            (self.snapshot(&capture, false), self.snapshot(&capture, true))
        }))
    }

    async fn read_capture(&self, original: isize) -> Result<Option<Arc<Capture>>, Failure> {
        match self.connector.capture(original).await {
            Ok(capture) => Ok(Some(Arc::new(capture))),
            Err(InputError::Stale) => Ok(None),
            #[cfg(target_os = "macos")]
            Err(InputError::Protected) => Ok(None),
            Err(_) => Err(Failure::Capture),
        }
    }

    fn snapshot(&self, capture: &Arc<Capture>, selected_only: bool) -> Option<Snapshot> {
        let range = {
            let checkpoints = self.checkpoints.lock().unwrap();
            let checkpoint = checkpoints
                .iter()
                .find(|(identity, _)| *identity == capture.identity)
                .map(|(_, checkpoint)| checkpoint);
            let range = if selected_only {
                capture.selection.as_ref().filter(|selection| !selection.range.is_empty())
                    .and_then(|selection| draft_range::select(&capture.text, Some(selection), None))
            } else {
                draft_range::select(&capture.text, capture.selection.as_ref(), checkpoint)
            };
            range.filter(|range| draft_range::preserves_literals(&capture.text, range))
        };
        let range = range?;
        let text = capture
            .text
            .get(range.clone())
            .filter(|text| valid_draft(text))?;
        Some(Snapshot {
            text: text.to_owned(),
            #[cfg(windows)]
            copy_only: capture.copy_only(),
            #[cfg(target_os = "macos")]
            copy_only: capture.copy_only,
            #[cfg(windows)]
            origin: capture.hwnd(),
            #[cfg(target_os = "macos")]
            origin: capture.origin,
            #[cfg(windows)]
            bounds: Some(capture.bounds),
            #[cfg(target_os = "macos")]
            bounds: capture.bounds,
            capture: Arc::clone(capture),
            range,
        })
    }

    pub async fn verify(&self, snapshot: &Snapshot, companion: Option<isize>) -> Result<(), Failure> {
        self.connector
            .verify(Arc::clone(&snapshot.capture), companion)
            .await
            .map_err(|_| Failure::Verify)
    }

    pub(super) fn remember_write(&self, snapshot: &Snapshot, prefix: &str) {
        let identity = &snapshot.capture.identity;
        let mut checkpoints = self.checkpoints.lock().unwrap();
        checkpoints.retain(|(previous, _)| previous != identity);
        checkpoints.insert(
            0,
            (
                identity.clone(),
                Checkpoint::new(snapshot.range.start, prefix),
            ),
        );
        checkpoints.truncate(MAX_CHECKPOINTS);
    }
}

pub async fn read_clipboard(source: ReadSource) -> Result<String, ReadError> {
    match tokio::time::timeout(
        Duration::from_secs(2),
        tauri::async_runtime::spawn_blocking(move || clipboard::read_text(source)),
    )
    .await
    {
        Ok(Ok(result)) => result,
        _ => Err(ReadError::Unavailable),
    }
}

pub async fn draft_after_capture(
    captured: Result<Option<Snapshot>, Failure>,
    original: isize,
    clipboard: impl Future<Output = Option<Result<String, ReadError>>>,
) -> Result<Option<Draft>, Failure> {
    match captured {
        Ok(snapshot) => Ok(snapshot.map(Draft::Input)),
        Err(Failure::Capture) => match clipboard.await {
            Some(Ok(text)) => Ok(Some(Draft::Clipboard { text, origin: original })),
            Some(Err(_)) => Err(Failure::Capture),
            None => Ok(None),
        },
        Err(error) => Err(error),
    }
}
