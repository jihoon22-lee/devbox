//! Activity collection policy (platform independent): consent, pause, privacy
//! rules and the offline buffer. Named observations leave this module only after
//! compiled rules; without compiled rules no app or title leaves (01 §6.2 fail-closed).
use devbox_activity::model::event::{Observation, ObservationKind};
use devbox_activity::model::privacy::{CompiledRules, PrivacyRules};
use devbox_win::activity_buffer::{Batch, OfflineBuffer};
use std::path::Path;

/// What the platform must do with the native hook after a state change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hook {
    Start,
    Stop,
    Keep,
}

#[derive(Debug, Default)]
pub struct Collector {
    consent: bool,
    paused: bool,
    /// `None`: not received from the daemon yet, or failed to compile.
    rules: Option<CompiledRules>,
    buffer: OfflineBuffer,
    /// Nameless stop control retained outside the evictable observation queue.
    /// It must reach the daemon before any observation after renewed consent.
    withdrawal: Option<Observation>,
    last_input_ms: i64,
    /// The foreground is an excluded process and its boundary is queued.
    excluded: bool,
}

impl Collector {
    /// Saved settings at app start: no `pause` is queued for a saved pause.
    pub fn restore(consent: bool, paused: bool) -> (Self, Hook) {
        let collector = Self {
            consent,
            paused,
            ..Self::default()
        };
        let hook = if collector.running() {
            Hook::Start
        } else {
            Hook::Keep
        };
        (collector, hook)
    }

    /// The native hook runs only with consent and while not paused.
    pub fn running(&self) -> bool {
        self.consent && !self.paused
    }

    pub fn consent(&self) -> bool {
        self.consent
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    /// Withdraw all unsent names/titles, but close any already-ingested session.
    /// A newer seq invalidates an uncertain uplink batch. Until ACK, keep the
    /// earliest cutoff: repeated off/on cannot turn unconfirmed time into activity.
    pub fn set_consent(&mut self, consent: bool) -> Hook {
        let was = self.running();
        let withdrawing = self.consent && !consent;
        self.consent = consent;
        self.excluded = false;
        if !consent {
            self.buffer.clear();
            if withdrawing {
                let cutoff = self
                    .withdrawal
                    .as_ref()
                    .map_or(self.last_input_ms, |boundary| boundary.last_input_ms);
                self.boundary(ObservationKind::Idle, cutoff, cutoff);
                self.withdrawal = self.buffer.drain(1).events.pop();
                self.buffer.clear();
            }
        }
        self.transition(was)
    }

    /// Pausing queues one `pause` (open sessions end now); later observations
    /// are dropped until resumed.
    pub fn set_paused(&mut self, paused: bool, at_ms: i64) -> Hook {
        let was = self.running();
        if paused && was {
            let last_input_ms = self.last_input_ms;
            self.boundary(ObservationKind::Pause, at_ms, last_input_ms);
        }
        self.paused = paused;
        self.excluded = false;
        self.transition(was)
    }

    fn transition(&self, was: bool) -> Hook {
        match (was, self.running()) {
            (false, true) => Hook::Start,
            (true, false) => Hook::Stop,
            _ => Hook::Keep,
        }
    }

    /// A nameless boundary. `Pause` (explicit pause) ends open sessions at
    /// `at_ms`; `Idle` ends them at `last_input_ms`, so time without input
    /// (an excluded lock screen, a suspend) is never counted.
    fn boundary(&mut self, kind: ObservationKind, at_ms: i64, last_input_ms: i64) -> u64 {
        self.buffer.push(Observation {
            seq: 0,
            at_ms,
            kind,
            app: None,
            title: None,
            last_input_ms: if last_input_ms == 0 {
                at_ms
            } else {
                last_input_ms
            },
        })
    }

    /// The daemon's rules (`activity.rules`); `None` or a compile failure fails closed
    /// (drops named observations until valid rules arrive, and closes any open session).
    pub fn configure(&mut self, rules: Option<&PrivacyRules>) {
        let had_rules = self.rules.is_some();
        self.rules = rules.and_then(|rules| CompiledRules::compile(rules).ok());
        if had_rules && self.rules.is_none() {
            if self.running() && self.last_input_ms > 0 && !self.excluded {
                let cutoff = self.last_input_ms;
                self.boundary(ObservationKind::Idle, cutoff, cutoff);
            }
            self.excluded = false;
        }
    }

    /// Applies consent, pause and the rules, then queues. Returns the `seq`
    /// given to the queued observation.
    pub fn accept(&mut self, mut observation: Observation) -> Option<u64> {
        if !self.running() {
            return None;
        }
        let title = observation.title.take();
        if let Some(app) = observation.app.take() {
            let Some(rules) = &self.rules else {
                // Fail-closed: without compiled exclusion rules, never queue raw app names.
                return None;
            };
            self.last_input_ms = self.last_input_ms.max(observation.last_input_ms);
            match rules.apply(&app, title.as_deref().unwrap_or("")) {
                // Excluded: one nameless `idle` boundary instead, so the
                // previous window's session ends at its last input and does
                // not absorb this time (v0.9.0 dropped the excluded session
                // after sessionizing). Not `pause`: that would extend it to
                // `at_ms` and store the idle tail (AU-K2).
                None => {
                    if observation.kind != ObservationKind::Foreground || self.excluded {
                        return None;
                    }
                    self.excluded = true;
                    return Some(self.boundary(
                        ObservationKind::Idle,
                        observation.at_ms,
                        observation.last_input_ms,
                    ));
                }
                Some((app, title)) => {
                    observation.app = Some(app);
                    observation.title = (!title.is_empty()).then_some(title);
                }
            }
            if observation.kind == ObservationKind::Foreground {
                self.excluded = false;
            }
        } else {
            self.last_input_ms = self.last_input_ms.max(observation.last_input_ms);
        }
        if self.excluded && observation.kind == ObservationKind::Input {
            return None;
        }
        Some(self.buffer.push(observation))
    }

    pub fn drain(&self, max: usize) -> Batch {
        let boundary = self.withdrawal.as_ref().filter(|_| max > 0);
        let mut batch = self
            .buffer
            .drain(max.saturating_sub(usize::from(boundary.is_some())));
        if let Some(boundary) = boundary {
            batch.events.insert(0, boundary.clone());
            batch.upto = batch.events.last().map_or(0, |event| event.seq);
        }
        batch
    }

    pub fn ack(&mut self, upto: u64) {
        self.buffer.ack(upto);
        if self
            .withdrawal
            .as_ref()
            .is_some_and(|event| event.seq <= upto)
        {
            self.withdrawal = None;
        }
    }

    #[cfg(test)]
    pub fn pending(&self) -> usize {
        self.buffer.len() + usize::from(self.withdrawal.is_some())
    }
}

/// Saving attempts for a consent or pause change.
pub const SAVE_ATTEMPTS: usize = 3;

/// A consent or pause change. Stopping (withdrawal, pause) takes effect before
/// saving and stays in effect if saving fails; starting waits for a successful
/// save. The save is retried, so a withdrawal is not resumed at the next start
/// by a stale `consent = true` unless every attempt failed (then it reports).
/// `run` gets each hook change without the collector locked.
pub fn change(
    collector: &std::sync::Mutex<Collector>,
    consent: Option<bool>,
    paused: Option<bool>,
    at_ms: i64,
    mut save: impl FnMut() -> std::io::Result<()>,
    mut run: impl FnMut(Hook),
) -> std::io::Result<()> {
    let mut apply = |consent: Option<bool>, paused: Option<bool>| {
        if let Some(paused) = paused {
            let hook = lock(collector).set_paused(paused, at_ms);
            run(hook);
        }
        if let Some(consent) = consent {
            let hook = lock(collector).set_consent(consent);
            run(hook);
        }
    };
    apply(consent.filter(|c| !c), paused.filter(|p| *p));
    let mut saved = save();
    for _ in 1..SAVE_ATTEMPTS {
        if saved.is_ok() {
            break;
        }
        saved = save();
    }
    if saved.is_ok() {
        apply(consent.filter(|c| *c), paused.filter(|p| !p));
    }
    saved
}

fn lock(collector: &std::sync::Mutex<Collector>) -> std::sync::MutexGuard<'_, Collector> {
    collector.lock().unwrap_or_else(|error| error.into_inner())
}

/// `runId` for this app start: the daemon accepts 1..=64 of `[A-Za-z0-9_-]`.
pub fn run_id(epoch_nanos: u128, pid: u32, random: u64) -> String {
    format!("{epoch_nanos:x}-{pid:x}-{random:x}")
}

/// v0.9.0 Knowledge keeps one `%LOCALAPPDATA%\com.devbox.v08.knowledge.i<suffix>`
/// per install; `active-stores.json` there means it may be collecting too.
/// Read-only existence check; links and junctions are not followed.
pub fn legacy_knowledge(local_app_data: &Path) -> bool {
    const PREFIX: &str = "com.devbox.v08.knowledge.i";
    let Ok(entries) = std::fs::read_dir(local_app_data) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let name = entry.file_name();
        let suffixed = name
            .to_str()
            .is_some_and(|name| name.len() > PREFIX.len() && name.starts_with(PREFIX));
        // `file_type` and `symlink_metadata` do not follow links (junctions on Windows).
        suffixed
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
            && std::fs::symlink_metadata(entry.path().join("active-stores.json"))
                .is_ok_and(|meta| meta.file_type().is_file())
    })
}

#[cfg(test)]
#[path = "activity_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "activity_consent_tests.rs"]
mod consent_tests;
