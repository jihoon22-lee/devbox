use std::collections::BTreeMap;

pub const CAPTURE: &str = "popout-capture-main";

/// No text leaves the capture WebView. A lease distinguishes reloads with the same revision.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureDraft {
    pub lease: u64,
    pub revision: u64,
    pub has_draft: bool,
}

pub fn note_window(label: &str) -> bool {
    label == "main" || label.starts_with("popout-note-") || label.starts_with("popout-code-")
}
#[derive(Default)]
pub struct Quit {
    sequence: u64,
    registrations: BTreeMap<String, u64>,
    capture: Option<CaptureDraft>,
    round: Option<Round>,
    pub approved: bool,
    epoch: u64,
    sealed: bool,
    pending_windows: usize,
}
struct Round {
    id: u64,
    windows: BTreeMap<String, (u64, Option<bool>)>,
    capture: CaptureDraft,
    failed: bool,
}
#[derive(Debug, PartialEq)]
pub enum Status {
    Waiting,
    Failed,
    Ready,
}
impl Quit {
    fn mutated(&mut self) {
        if self.sealed && self.approved {
            return;
        }
        self.epoch = self.epoch.wrapping_add(1);
        if self.approved {
            self.round = None;
        }
        self.approved = false;
        if let Some(round) = &mut self.round {
            round.failed = true;
        }
    }
    pub fn epoch(&self) -> u64 {
        self.epoch
    }
    pub fn reserve_window(&mut self) -> bool {
        if self.sealed {
            return false;
        }
        self.mutated();
        self.pending_windows += 1;
        true
    }
    pub fn complete_window(&mut self) {
        self.pending_windows = self.pending_windows.saturating_sub(1);
    }
    pub fn seal(&mut self, id: u64, labels: &[String]) -> bool {
        if self.status(id, labels) != Status::Ready {
            return false;
        }
        self.sealed = true;
        self.approved = true;
        true
    }
    pub fn revoke(&mut self, id: u64) {
        if let Some(round) = &mut self.round
            && round.id == id
        {
            self.sealed = false;
            self.approved = false;
            round.failed = true;
        }
    }
    pub fn unseal(&mut self, id: u64) {
        if self.round.as_ref().is_some_and(|round| round.id == id) {
            self.sealed = false;
            self.finish(id, false);
        }
    }
    pub fn sealed(&self) -> bool {
        self.sealed
    }
    pub fn can_show_capture(&self) -> bool {
        !self.sealed && self.round.is_none()
    }
    /// A deferred capture must never invalidate a quit that started while it waited.
    pub fn reserve_capture(&mut self) -> bool {
        self.can_show_capture() && self.reserve_window()
    }
    pub fn hold(&mut self) {
        self.sealed = true;
        self.approved = false;
        if let Some(round) = &mut self.round {
            round.failed = true;
        }
    }
    pub fn register(&mut self, label: &str) -> u64 {
        if self.sealed && self.approved {
            return 0;
        }
        self.mutated();
        self.sequence += 1;
        self.invalidate(label);
        self.registrations.insert(label.into(), self.sequence);
        self.sequence
    }
    pub fn unregister(&mut self, label: &str, lease: u64) {
        if self.registrations.get(label) == Some(&lease) {
            self.mutated();
            self.invalidate(label);
            self.registrations.remove(label);
        }
    }
    pub fn invalidate(&mut self, label: &str) {
        if self.sealed {
            return;
        }
        if label == CAPTURE {
            self.registrations.remove(CAPTURE);
            self.capture = None;
        }
        if self.approved {
            self.round = None;
        }
        self.approved = false;
        if let Some(round) = &mut self.round
            && round.windows.contains_key(label)
        {
            round.failed = true;
        }
    }
    pub fn capture_draft(&self, present: bool) -> Option<CaptureDraft> {
        if present {
            self.capture
                .filter(|draft| self.registrations.get(CAPTURE) == Some(&draft.lease))
        } else if self.registrations.contains_key(CAPTURE) {
            None
        } else {
            Some(CaptureDraft::default())
        }
    }
    pub fn report_capture(&mut self, draft: CaptureDraft) -> bool {
        if self.registrations.get(CAPTURE) != Some(&draft.lease) {
            return false;
        }
        if let Some(current) = self.capture
            && current.lease == draft.lease
            && current.revision >= draft.revision
        {
            return current == draft;
        }
        if self.sealed && self.approved {
            return false;
        }
        // Also invalidates outstanding install tickets and any round already awaiting ACKs.
        self.mutated();
        self.capture = Some(draft);
        true
    }
    /// Installation never has permission to discard a capture.
    pub fn start(&mut self, labels: Vec<String>) -> Option<u64> {
        let capture = self.capture_draft(labels.iter().any(|label| label == CAPTURE))?;
        if capture.has_draft {
            return None;
        }
        self.start_confirmed(labels, capture)
    }
    pub fn start_confirmed(&mut self, labels: Vec<String>, capture: CaptureDraft) -> Option<u64> {
        if self.round.is_some() || self.approved || self.sealed || self.pending_windows > 0 {
            return None;
        }
        if self.capture_draft(labels.iter().any(|label| label == CAPTURE))? != capture {
            return None;
        }
        let windows: Option<BTreeMap<_, _>> = labels
            .into_iter()
            .map(|label| {
                self.registrations
                    .get(&label)
                    .map(|lease| (label.clone(), (*lease, None)))
            })
            .collect();
        self.sequence += 1;
        self.round = Some(Round {
            id: self.sequence,
            windows: windows?,
            capture,
            failed: false,
        });
        Some(self.sequence)
    }
    pub fn ack(&mut self, label: &str, lease: u64, id: u64, safe: bool) {
        if label == CAPTURE {
            return;
        }
        let Some(round) = &mut self.round else {
            return;
        };
        if round.id != id {
            return;
        }
        if let Some((expected, answer)) = round.windows.get_mut(label)
            && *expected == lease
            && answer.is_none()
        {
            *answer = Some(safe);
        }
    }
    /// Only a frozen capture renderer can acknowledge its own generation.
    pub fn ack_capture(&mut self, id: u64, draft: CaptureDraft, safe: bool) -> bool {
        let Some(round) = self.round.as_mut().filter(|round| round.id == id) else {
            return false;
        };
        let Some((lease, answer)) = round.windows.get_mut(CAPTURE) else {
            return false;
        };
        if *lease != draft.lease || round.failed {
            return false;
        }
        if !self.sealed {
            *answer = Some(safe && *answer != Some(false) && draft == round.capture);
        }
        *answer == Some(true)
    }
    pub fn capture_ready(&self, id: u64) -> bool {
        self.round.as_ref().is_some_and(|round| {
            round.id == id
                && !round.failed
                && round
                    .windows
                    .get(CAPTURE)
                    .is_none_or(|(_, answer)| *answer == Some(true))
        })
    }
    pub fn status(&self, id: u64, labels: &[String]) -> Status {
        let Some(round) = &self.round else {
            return Status::Failed;
        };
        if self.pending_windows > 0
            || round.id != id
            || round.failed
            || self.capture_draft(round.windows.contains_key(CAPTURE)) != Some(round.capture)
            || labels.len() != round.windows.len()
            || labels
                .iter()
                .any(|label| !round.windows.contains_key(label))
            || round.windows.values().any(|(_, ack)| *ack == Some(false))
        {
            return Status::Failed;
        }
        if round.windows.values().all(|(_, ack)| *ack == Some(true)) {
            Status::Ready
        } else {
            Status::Waiting
        }
    }
    pub fn finish(&mut self, id: u64, approved: bool) {
        if self.round.as_ref().is_some_and(|round| round.id == id) {
            if !approved {
                self.round = None;
            }
            self.approved = approved;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn windows() -> Vec<String> {
        vec!["main".into(), "popout-note-a".into()]
    }
    #[test]
    fn capture_without_a_report_cannot_approve_quit_or_install() {
        let mut quit = Quit::default();
        let label = "popout-capture-main";
        quit.register("main");
        quit.register(label);
        assert!(quit.start(vec!["main".into(), label.into()]).is_none());
    }
    #[test]
    fn all_windows_must_ack_same_round_and_lease() {
        assert!(note_window("main"));
        assert!(note_window("popout-note-a"));
        assert!(note_window("popout-code-a"));
        assert!(!note_window("popout-terminal-a"));
        let mut quit = Quit::default();
        let main = quit.register("main");
        let popout = quit.register("popout-note-a");
        let round = quit.start(windows()).expect("registered window round");
        assert!(quit.start(windows()).is_none());
        quit.ack("main", main, round, true);
        quit.ack("popout-note-a", main, round, true);
        quit.ack("other", popout, round, true);
        quit.ack("popout-note-a", popout, round - 1, true);
        assert_eq!(quit.status(round, &windows()), Status::Waiting);
        assert!(!quit.approved);
        quit.ack("popout-note-a", popout, round, true);
        assert_eq!(quit.status(round, &windows()), Status::Ready);
        quit.finish(round, true);
        assert!(quit.approved);
        assert!(quit.start(windows()).is_none());
    }
    #[test]
    fn failure_rolls_back_and_stale_ack_cannot_approve_retry() {
        let mut quit = Quit::default();
        let main = quit.register("main");
        let popout = quit.register("popout-note-a");
        let first = quit.start(windows()).expect("registered window round");
        quit.ack("main", main, first, true);
        quit.ack("popout-note-a", popout, first, false);
        assert_eq!(quit.status(first, &windows()), Status::Failed);
        quit.finish(first, false);
        let next = quit.start(windows()).expect("registered window round");
        quit.ack("main", main, first, true);
        quit.ack("popout-note-a", popout, first, true);
        assert_eq!(quit.status(next, &windows()), Status::Waiting);
        assert!(!quit.approved);
    }
    #[test]
    fn startup_without_a_document_session_and_timeout_retry() {
        let mut quit = Quit::default();
        let lease = quit.register("main");
        let labels = vec!["main".into()];
        let timed_out = quit.start(labels.clone()).expect("startup round");
        assert_eq!(quit.status(timed_out, &labels), Status::Waiting);
        quit.finish(timed_out, false);
        assert!(!quit.approved);
        let next = quit.start(labels.clone()).expect("retry round");
        quit.ack("main", lease, timed_out, true);
        assert_eq!(quit.status(next, &labels), Status::Waiting);
        quit.ack("main", lease, next, true);
        assert_eq!(quit.status(next, &labels), Status::Ready);
    }
    #[test]
    fn unavailable_reloaded_destroyed_or_new_windows_cannot_exit() {
        let mut quit = Quit::default();
        assert!(quit.start(windows()).is_none());
        let main = quit.register("main");
        let popout = quit.register("popout-note-a");
        let round = quit.start(windows()).expect("registered window round");
        quit.ack("main", main, round, true);
        quit.ack("popout-note-a", popout, round, true);
        let mut extra = windows();
        extra.push("popout-note-new".into());
        assert_eq!(quit.status(round, &extra), Status::Failed);
        let next_lease = quit.register("popout-note-a");
        quit.unregister("popout-note-a", popout);
        assert_eq!(quit.status(round, &windows()), Status::Failed);
        quit.finish(round, false);
        let next = quit.start(windows()).expect("registered window round");
        quit.ack("popout-note-a", next_lease, next, true);
        quit.invalidate("main");
        assert_eq!(quit.status(next, &windows()), Status::Failed);
    }
    #[test]
    fn late_registration_after_finish_revokes_the_exitrequested_authorization() {
        let mut quit = Quit::default();
        let main = quit.register("main");
        let labels = vec!["main".into()];
        let round = quit.start(labels.clone()).unwrap();
        quit.ack("main", main, round, true);
        assert_eq!(quit.status(round, &labels), Status::Ready);
        // Mirrors platform quit's UI closure, then a late WebView registration, then ExitRequested.
        quit.finish(round, true);
        quit.register("popout-note-late");
        assert!(
            !quit.approved,
            "ExitRequested must not trust approval from the older window/lease set"
        );
    }

    #[test]
    fn reservations_and_seal_gate_both_creation_and_registration() {
        let mut quit = Quit::default();
        let main = quit.register("main");
        let labels = vec!["main".into()];
        let epoch = quit.epoch();
        assert!(quit.reserve_window());
        assert!(quit.epoch() > epoch);
        assert!(quit.start(labels.clone()).is_none());
        quit.complete_window();
        let first = quit.start(labels.clone()).unwrap();
        quit.ack("main", main, first, true);
        assert!(quit.reserve_window());
        quit.complete_window();
        assert!(!quit.seal(first, &labels));
        quit.finish(first, false);
        let second = quit.start(labels.clone()).unwrap();
        quit.ack("main", main, second, true);
        assert!(quit.seal(second, &labels));
        assert!(quit.sealed());
        quit.unseal(first);
        assert!(quit.sealed(), "stale abort cannot release another round");
        assert!(!quit.reserve_window());
        assert_eq!(quit.register("popout-note-late"), 0);
        assert!(quit.approved);
        quit.unseal(second);
        assert!(!quit.approved);
        assert!(!quit.sealed());
        let third = quit.start(labels.clone()).unwrap();
        quit.hold();
        assert_ne!(
            quit.register("main"),
            0,
            "existing renderer can renew its lease during disarmed cleanup"
        );
        assert!(!quit.approved);
        assert!(!quit.reserve_window());
        quit.unseal(third);
        assert!(quit.start(labels).is_some());
    }
}

#[cfg(test)]
#[path = "quit_capture_tests.rs"]
mod capture_tests;
