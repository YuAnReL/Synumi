use crate::{platform_input::system, review::MAX_DRAFT_BYTES};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

const FRESH: Duration = Duration::from_secs(15);
const SAMPLE: Duration = Duration::from_millis(150);

#[derive(Clone, Copy)]
pub struct ReadSource {
    pressed_at: Instant,
    version: isize,
    copy_age: Option<u64>,
}

#[derive(Default)]
struct Recent {
    last: Option<ReadSource>,
    // The change could have happened at any point since the last observation.
    earliest: Option<Instant>,
    ignored: Option<isize>,
}

impl Recent {
    fn observe(&mut self, source: ReadSource) {
        if self
            .last
            .is_some_and(|last| last.pressed_at > source.pressed_at)
        {
            return;
        }
        if self.last.is_none_or(|last| last.version != source.version) {
            self.earliest = self.last.map(|last| last.pressed_at);
            if self.ignored != Some(source.version) {
                self.ignored = None;
            }
        }
        self.last = Some(source);
    }

    fn eligible(&self, source: ReadSource) -> bool {
        self.age(source).is_some_and(|age| age <= FRESH)
    }

    fn age(&self, source: ReadSource) -> Option<Duration> {
        if source.version < 0 || self.ignored == Some(source.version)
            || self.last.is_none_or(|last| last.version != source.version)
        {
            return None;
        }
        source.pressed_at.checked_duration_since(self.earliest?)
    }
}

static RECENT: Mutex<Recent> = Mutex::new(Recent {
    last: None,
    earliest: None,
    ignored: None,
});

impl ReadSource {
    pub fn at_shortcut() -> Self {
        let version = system::pasteboard_version();
        let mut source = Self {
            pressed_at: Instant::now(),
            version,
            copy_age: None,
        };
        if let Ok(mut recent) = RECENT.lock() {
            recent.observe(source);
            source.copy_age = recent.age(source).map(|age| age.as_millis() as u64);
        }
        source
    }

    pub fn copy_age(self) -> Option<u64> { self.copy_age }
}

pub struct Listener(tauri::async_runtime::JoinHandle<()>);

impl Listener {
    pub fn start() -> Option<Self> {
        ReadSource::at_shortcut();
        Some(Self(tauri::async_runtime::spawn(async {
            loop {
                tokio::time::sleep(SAMPLE).await;
                let _ = tauri::async_runtime::spawn_blocking(ReadSource::at_shortcut).await;
            }
        })))
    }

    pub fn stop(&self) {
        self.0.abort();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadError {
    Unavailable,
    NoText,
    TooLarge,
    Changed,
    PermissionDenied,
}

fn read_error(status: i32) -> ReadError {
    match status {
        2 => ReadError::Changed,
        3 => ReadError::NoText,
        4 => ReadError::TooLarge,
        5 => ReadError::PermissionDenied,
        _ => ReadError::Unavailable,
    }
}

pub fn read_text(source: ReadSource) -> Result<String, ReadError> {
    if !RECENT
        .lock()
        .map_err(|_| ReadError::Unavailable)?
        .eligible(source)
    {
        return Err(ReadError::NoText);
    }
    read_current_text(source)
}

pub fn read_current_text(source: ReadSource) -> Result<String, ReadError> {
    if source.version < 0 || system::pasteboard_version() != source.version {
        return Err(ReadError::Changed);
    }
    let text = system::pasteboard_read(source.version, MAX_DRAFT_BYTES).map_err(read_error)?;
    if text.trim().is_empty() || text.contains('\0') {
        return Err(ReadError::NoText);
    }
    Ok(text)
}

pub fn read_image(source: ReadSource, limit: usize) -> Result<Option<Vec<u8>>, ReadError> {
    if source.version < 0 || system::pasteboard_version() != source.version {
        return Err(ReadError::Changed);
    }
    match system::pasteboard_read_image(source.version, limit).map_err(read_error) {
        Ok(image) => Ok(Some(image)),
        Err(ReadError::NoText) => Ok(None),
        Err(error) => Err(error),
    }
}

pub(crate) fn ignore_version(version: isize) {
    if let Ok(mut recent) = RECENT.lock() {
        recent.ignored = Some(version);
    }
}

pub(crate) fn observe_user_copy(version: isize) {
    if let Ok(mut recent) = RECENT.lock() {
        let now = Instant::now();
        recent.observe(ReadSource { pressed_at: now, version, copy_age: None });
        recent.ignored = None;
        recent.earliest = Some(now);
    }
}

pub fn ignore_copied_suggestion() {
    ignore_version(system::pasteboard_version());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_changes_are_timed_conservatively_and_own_writes_do_not_loop() {
        let now = Instant::now();
        let source = |version, seconds| ReadSource {
            version,
            pressed_at: now + Duration::from_secs(seconds),
            copy_age: None,
        };
        let mut recent = Recent::default();
        recent.observe(source(2, 0));
        assert!(!recent.eligible(source(2, 0)));
        recent.observe(source(3, 1));
        assert!(recent.eligible(source(3, 15)));
        assert!(!recent.eligible(source(3, 16)));
        assert!(!recent.eligible(source(2, 1)));
        recent.ignored = Some(3);
        assert!(!recent.eligible(source(3, 1)));
        recent.observe(source(4, 2));
        assert!(recent.eligible(source(4, 2)));
    }
}
