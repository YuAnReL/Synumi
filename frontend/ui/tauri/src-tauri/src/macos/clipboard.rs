use crate::{input::system, review::MAX_DRAFT_BYTES};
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
        source.version >= 0
            && self.ignored != Some(source.version)
            && self.last.is_some_and(|last| last.version == source.version)
            && self
                .earliest
                .and_then(|earliest| source.pressed_at.checked_duration_since(earliest))
                .is_some_and(|age| age <= FRESH)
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
        let source = Self {
            pressed_at: Instant::now(),
            version,
        };
        if let Ok(mut recent) = RECENT.lock() {
            recent.observe(source);
        }
        source
    }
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
}

pub fn read_text(source: ReadSource) -> Result<String, ReadError> {
    if !RECENT
        .lock()
        .map_err(|_| ReadError::Unavailable)?
        .eligible(source)
    {
        return Err(ReadError::NoText);
    }
    let text =
        system::pasteboard_read(source.version, MAX_DRAFT_BYTES).map_err(|code| match code {
            3 => ReadError::NoText,
            4 => ReadError::TooLarge,
            _ => ReadError::Unavailable,
        })?;
    if text.trim().is_empty() || text.contains('\0') {
        return Err(ReadError::NoText);
    }
    Ok(text)
}

fn ignore_version(version: isize) {
    if let Ok(mut recent) = RECENT.lock() {
        recent.ignored = Some(version);
    }
}

pub fn ignore_copied_suggestion() {
    ignore_version(system::pasteboard_version());
}

pub fn write_suggestion(text: &str) -> bool {
    let Some(version) = system::pasteboard_write(text) else {
        return false;
    };
    ignore_version(version);
    true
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
