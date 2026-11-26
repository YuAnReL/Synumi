use std::time::Instant;

pub const MAX_DRAFT_BYTES: usize = 128 * 1024;

pub fn valid_draft(text: &str) -> bool {
    text.len() <= MAX_DRAFT_BYTES && !text.trim().is_empty()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Capturing,
    Confirming,
    Refining,
    Ready,
    Applying,
}

pub struct Job<S> {
    pub id: u64,
    pub phase: Phase,
    pub snapshot: Option<S>,
    pub preview: Option<String>,
    pub proposal: Option<String>,
    deadline: Option<Instant>,
}

impl<S> Job<S> {
    pub fn expired(&self, now: Instant) -> bool {
        self.deadline.is_some_and(|deadline| now >= deadline)
    }

    pub fn shows_text(&self) -> bool {
        matches!(self.phase, Phase::Confirming | Phase::Ready) || self.preview.is_some()
    }
}

pub struct Gate<S> {
    sequence: u64,
    job: Option<Job<S>>,
}

impl<S: Clone> Gate<S> {
    pub fn new() -> Self {
        Self {
            sequence: 0,
            job: None,
        }
    }

    pub fn job(&self) -> Option<&Job<S>> {
        self.job.as_ref()
    }

    pub fn start(&mut self) -> Option<u64> {
        if self.job.is_some() {
            return None;
        }
        self.sequence = self.sequence.checked_add(1)?;
        self.job = Some(Job {
            id: self.sequence,
            phase: Phase::Capturing,
            snapshot: None,
            preview: None,
            proposal: None,
            deadline: None,
        });
        Some(self.sequence)
    }

    pub fn captured(
        &mut self,
        id: u64,
        snapshot: S,
        deadline: Instant,
        requires_confirmation: bool,
    ) -> bool {
        let Some(job) = self
            .job
            .as_mut()
            .filter(|job| job.id == id && job.phase == Phase::Capturing)
        else {
            return false;
        };
        job.phase = if requires_confirmation {
            Phase::Confirming
        } else {
            Phase::Refining
        };
        job.snapshot = Some(snapshot);
        job.deadline = Some(deadline);
        true
    }

    pub fn confirm(&mut self, id: u64, now: Instant) -> Option<S> {
        let job = self
            .job
            .as_mut()
            .filter(|job| job.id == id && job.phase == Phase::Confirming && !job.expired(now))?;
        let snapshot = job.snapshot.clone()?;
        job.phase = Phase::Refining;
        Some(snapshot)
    }

    pub fn suggest(&mut self, id: u64, proposal: String, now: Instant) -> bool {
        let Some(job) = self
            .job
            .as_mut()
            .filter(|job| job.id == id && job.phase == Phase::Refining && !job.expired(now))
        else {
            return false;
        };
        if !valid_draft(&proposal) {
            return false;
        }
        job.phase = Phase::Ready;
        job.preview = None;
        job.proposal = Some(proposal);
        true
    }

    pub fn preview(&mut self, id: u64, text: String, now: Instant) -> bool {
        let Some(job) = self
            .job
            .as_mut()
            .filter(|job| job.id == id && job.phase == Phase::Refining && !job.expired(now))
        else {
            return false;
        };
        if !valid_draft(&text) {
            return false;
        }
        job.preview = Some(text);
        true
    }

    pub fn edit(&mut self, id: u64, text: String, now: Instant) -> bool {
        let Some(job) = self
            .job
            .as_mut()
            .filter(|job| job.id == id && job.phase == Phase::Ready && !job.expired(now))
        else {
            return false;
        };
        if text.len() > MAX_DRAFT_BYTES {
            return false;
        }
        job.proposal = Some(text);
        true
    }

    // A matching, unexpired explicit decision consumes this review before any I/O.
    pub fn claim(&mut self, id: u64, text: Option<String>, now: Instant) -> Option<(S, String)> {
        let job = self
            .job
            .as_mut()
            .filter(|job| job.id == id && job.phase == Phase::Ready && !job.expired(now))?;
        let replacement = text.or_else(|| job.proposal.clone())?;
        if !valid_draft(&replacement) {
            return None;
        }
        let snapshot = job.snapshot.clone()?;
        job.phase = Phase::Applying;
        job.proposal = None;
        Some((snapshot, replacement))
    }

    pub fn cancel(&mut self, id: Option<u64>) -> bool {
        let Some(job) = self
            .job
            .as_ref()
            .filter(|job| id.is_none_or(|id| job.id == id) && job.phase != Phase::Applying)
        else {
            return false;
        };
        debug_assert_ne!(job.phase, Phase::Applying);
        self.job = None;
        true
    }

    pub fn complete(&mut self, id: u64) -> bool {
        if !self
            .job
            .as_ref()
            .is_some_and(|job| job.id == id && job.phase == Phase::Applying)
        {
            return false;
        }
        self.job = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn capture(gate: &mut Gate<&'static str>, now: Instant) -> u64 {
        let id = gate.start().unwrap();
        assert!(gate.captured(
            id,
            "original input identity",
            now + Duration::from_secs(300),
            false
        ));
        id
    }

    #[test]
    fn only_the_ready_job_can_be_applied_and_its_decision_is_single_use() {
        let mut gate = Gate::new();
        let now = Instant::now();
        let id = capture(&mut gate, now);
        assert_eq!(gate.claim(id, Some("Supplied edit".into()), now), None);
        assert!(gate.start().is_none());
        assert!(gate.suggest(id, "Suggested wording".into(), now));
        assert!(gate.edit(id, "Final wording".into(), now));
        assert_eq!(
            gate.claim(id, None, now),
            Some(("original input identity", "Final wording".into()))
        );
        assert_eq!(gate.claim(id, None, now), None);
        assert!(!gate.cancel(Some(id)));
        assert!(gate.complete(id));
        assert!(gate.job().is_none());
    }

    #[test]
    fn a_preview_cannot_be_applied_edited_or_reused_by_a_later_job() {
        let mut gate = Gate::new();
        let now = Instant::now();
        let first = capture(&mut gate, now);
        assert!(gate.preview(first, "First partial".into(), now));
        let job = gate.job().unwrap();
        assert_eq!(job.preview.as_deref(), Some("First partial"));
        assert!(job.proposal.is_none());
        assert!(job.shows_text());
        assert!(!gate.edit(first, "Attempted edit".into(), now));
        assert_eq!(gate.claim(first, Some("Attempted Apply".into()), now), None);
        assert!(gate.cancel(Some(first)));

        let next = capture(&mut gate, now);
        assert!(!gate.preview(first, "Late partial".into(), now));
        assert!(!gate.preview(
            next,
            "Expired partial".into(),
            now + Duration::from_secs(301)
        ));
        assert!(gate.job().unwrap().preview.is_none());
        assert!(gate.preview(next, "Current partial".into(), now));
        assert!(gate.suggest(next, "Validated suggestion".into(), now));
        assert!(!gate.preview(next, "Late submission".into(), now));
        assert!(gate.job().unwrap().preview.is_none());
        assert_eq!(
            gate.claim(next, None, now),
            Some(("original input identity", "Validated suggestion".into()))
        );
    }

    #[test]
    fn cancellation_cannot_grant_a_later_draft_permission() {
        let mut gate = Gate::new();
        let now = Instant::now();
        let old = capture(&mut gate, now);
        assert!(gate.cancel(Some(old)));
        let new = capture(&mut gate, now);
        assert!(!gate.suggest(old, "late response".into(), now));
        assert!(gate.suggest(new, "new response".into(), now));
        assert!(!gate.edit(old, "late edit".into(), now));
        assert!(!gate.cancel(Some(old)));
        assert_eq!(gate.claim(old, None, now), None);
        assert_eq!(
            gate.claim(new, None, now),
            Some(("original input identity", "new response".into()))
        );
    }

    #[test]
    fn expired_or_invalid_edits_cannot_be_applied() {
        let mut gate = Gate::new();
        let now = Instant::now();
        let id = capture(&mut gate, now);
        assert!(gate.suggest(id, "unchanged wording".into(), now));
        assert!(gate.edit(id, " ".into(), now));
        assert_eq!(gate.claim(id, None, now), None);
        assert_eq!(
            gate.claim(id, Some("😀".repeat(MAX_DRAFT_BYTES / 4 + 1)), now),
            None
        );
        assert!(gate.edit(id, "valid edit".into(), now));
        assert_eq!(gate.claim(id, None, now + Duration::from_secs(300)), None);
        assert!(gate.cancel(Some(id)));
    }

    #[test]
    fn clipboard_snapshot_requires_one_current_explicit_confirmation() {
        let mut gate = Gate::new();
        let now = Instant::now();
        let deadline = now + Duration::from_secs(2);
        let dismissed = gate.start().unwrap();
        assert!(gate.captured(dismissed, "previous clipboard", deadline, true));
        assert!(gate.cancel(Some(dismissed)));

        let id = gate.start().unwrap();
        assert!(gate.captured(id, "original clipboard", deadline, true));
        assert!(!gate.suggest(id, "unsolicited suggestion".into(), now));
        assert!(!gate.edit(id, "not the clipboard".into(), now));
        assert_eq!(gate.claim(id, None, now), None);
        assert_eq!(gate.confirm(dismissed, now), None);
        assert_eq!(gate.confirm(id, deadline), None);
        assert_eq!(gate.confirm(id, now), Some("original clipboard"));
        assert_eq!(gate.confirm(id, now), None);
        assert!(gate.suggest(id, "suggested wording".into(), now));
    }
}
