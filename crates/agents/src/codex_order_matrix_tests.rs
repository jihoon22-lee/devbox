//! Deterministic CLI rollouts, wall clock jumps and two-second background passes.
//! Starts here have already passed launch verification. The real rollout crossing
//! launch time is covered by codex_correlation_tests.
use super::*;
use crate::model::FollowUp;

#[path = "codex_flow_tests.rs"]
mod flows;

const HOUR: i64 = 3_600_000;
const SENT: &str = "do the next thing";

struct File {
    stamp: Stamp,
    // The tracker only verifies the newest turn of a primary rollout.
    latest: Option<(String, i64, u64, String)>,
}

impl File {
    fn seen(&self, index: usize) -> Option<Binding> {
        let (turn, start, offset, _) = self.latest.as_ref()?;
        let mut seen = Binding::new(1);
        seen.thread_id = Some(index.to_string());
        seen.turn_id = Some(turn.clone());
        seen.turn_started_ms = Some(*start);
        seen.turn_offset = Some(*offset);
        seen.rollout = Some(index.to_string().into());
        seen.rollout_stamp = Some(Box::new(self.stamp.clone()));
        Some(seen)
    }
}

struct World {
    mono: i64,
    step: i64,
    next_pass: i64,
    touched: i64,
    busy: bool,
    redrawn: bool,
    shared: bool,
    sampled: bool,
    has_text: bool,
    files: Vec<File>,
    binding: Binding,
    task: AgentTask,
    notices: Vec<(i64, Option<String>)>,
}

fn task() -> AgentTask {
    serde_json::from_value(serde_json::json!({
        "id":"a","projectId":"p","title":"owned","profile":"codex","baseBranch":"main",
        "location":"project","workdir":"/owned","terminalId":"term","state":"running",
        "port":20000,"prompt":"the first thing","followUps":[],"createdMs":1,"updatedMs":1
    }))
    .expect("task")
}

impl World {
    fn new(task: AgentTask, shared: bool, sampled: bool) -> Self {
        let mono = 10_000_000_000;
        Self {
            mono,
            step: 0,
            next_pass: mono,
            touched: mono,
            busy: true,
            redrawn: true,
            shared,
            sampled,
            has_text: true,
            files: vec![],
            binding: Binding::new(1),
            task,
            notices: vec![],
        }
    }

    fn now(&self) -> i64 {
        self.mono + self.step
    }

    fn file(&mut self) -> usize {
        let index = self.files.len();
        let created = std::time::UNIX_EPOCH + std::time::Duration::from_millis(self.now() as u64);
        let file = serde_json::from_value(serde_json::json!({
            "identity":[1,index], "created":created
        }))
        .expect("file id");
        self.files.push(File {
            stamp: Stamp {
                file,
                len: 1,
                modified_ms: Some(self.now()),
                changed_ms: self.now(),
                usage_after_start: false,
            },
            latest: None,
        });
        index
    }

    fn append(&mut self, index: usize) {
        let now = self.now();
        let stamp = &mut self.files[index].stamp;
        stamp.len += 1;
        stamp.modified_ms = Some(now);
        stamp.changed_ms = now;
    }

    fn start(&mut self, index: usize, turn: &str, text: &str, skew: i64) {
        self.pane(true);
        let at = self.now() + skew;
        let file = &mut self.files[index];
        file.latest = Some((turn.into(), at, file.stamp.len, text.into()));
        file.stamp.usage_after_start = true;
        self.append(index); // task_started
        self.append(index); // token_count
    }

    fn pane(&mut self, busy: bool) {
        self.touched = self.mono;
        self.busy = busy;
        self.redrawn = true;
    }

    fn wait(&mut self, ms: i64) {
        let until = self.mono + ms;
        while self.next_pass <= until {
            self.mono = self.mono.max(self.next_pass);
            self.next_pass += 2_000;
            self.poll();
            if !self.busy
                && self.redrawn
                && self.mono - self.touched >= 10_000
                && self.binding.unproven_end(&self.task)
                && self.binding.quiet_end(&mut self.task)
            {
                apply_event(
                    &mut self.task,
                    &AgentEvent::TurnComplete { message: None },
                    self.mono,
                );
                self.touched = self.mono;
                self.notices.push((self.mono, None));
            }
        }
        self.mono = until;
    }

    fn bound(&self) -> Option<usize> {
        self.binding
            .thread_id
            .as_ref()
            .map(|id| id.parse().expect("thread"))
    }

    fn poll(&mut self) {
        let index = if let Some(index) = self.bound() {
            index
        } else {
            if self.shared {
                return;
            }
            let mut possible = self
                .files
                .iter()
                .enumerate()
                .filter(|(_, f)| f.latest.is_some());
            let Some((i, _)) = possible.next() else {
                return;
            };
            if possible.next().is_some() {
                return;
            }
            i
        };
        let Some(seen) = self.files[index].seen(index) else {
            return;
        };
        if let Some(next) = self.binding.polled(seen, self.now())
            && (self.binding.turn_id != next.turn_id || self.binding.thread_id != next.thread_id)
        {
            self.binding = next;
            self.touched = self.mono;
            apply_event(
                &mut self.task,
                &AgentEvent::SessionStarted {
                    session_id: index.to_string(),
                },
                self.mono,
            );
            apply_event(&mut self.task, &AgentEvent::PromptSubmitted, self.mono);
        }
    }

    fn report(&mut self, index: usize, turn: &str, newer: bool) {
        let file = &self.files[index];
        let Some((id, _, _, text)) = &file.latest else {
            return;
        };
        if id != turn {
            return;
        }
        let seen = file.seen(index).expect("verified");
        let candidate = CodexCompletionCandidate {
            thread_id: index.to_string(),
            turn_id: turn.into(),
            cwd: self.task.workdir.clone(),
            message: None,
            last_input: self.has_text.then(|| text.clone()),
        };
        let mut instruction = self.task.codex_instruction();
        if newer {
            instruction = (instruction.0 - 1, None);
        }
        let now = self.now();
        if let Some(announce) =
            self.binding
                .codex_report(&mut self.task, seen, candidate, true, instruction, now)
        {
            self.touched = self.mono;
            if announce {
                self.notices.push((self.mono, Some(turn.into())));
            }
        }
    }

    fn reserve(&mut self, text: &str) {
        let file = self.bound().map(|i| BoundFile {
            thread: i.to_string(),
            file: self.files[i].stamp.file.clone(),
            end: Some(self.files[i].stamp.len),
        });
        let before = self.bound().and_then(|i| {
            self.files[i]
                .latest
                .as_ref()
                .map(|(turn, ..)| (i.to_string(), turn.clone()))
        });
        let samples = if self.sampled {
            let ends: Vec<_> = self
                .files
                .iter()
                .map(|f| (&f.stamp.file, f.stamp.len))
                .collect();
            serde_json::from_value(serde_json::to_value(ends).expect("lengths")).expect("samples")
        } else {
            Samples::default()
        };
        let ready = Ready {
            checked_ms: self.now(),
            samples,
            file,
            instruction: String::new(),
            ended: None,
        };
        self.wait(200);
        let id = self.task.follow_ups.len().to_string();
        self.binding.codex_send = Some(
            BeforeSend {
                before,
                ready: Some(Box::new(ready)),
            }
            .reserve(id.clone()),
        );
        self.task.follow_ups.push(FollowUp {
            at_ms: self.now(),
            text: text.into(),
            instruction_id: Some(id),
            delivery: Some(InstructionDelivery::Pending),
        });
        apply_event(&mut self.task, &AgentEvent::UserInstructed, self.mono);
        self.touched = self.mono;
        self.redrawn = false;
    }

    fn deliver(&mut self) {
        let now = self.now();
        let entry = self.task.follow_ups.last_mut().expect("reserved");
        entry.delivery = Some(InstructionDelivery::Delivered);
        let id = entry.instruction_id.clone().expect("instruction");
        if self
            .binding
            .settle_codex_send(
                &mut self.task,
                &id,
                Some(InstructionDelivery::Delivered),
                true,
                now,
            )
            .is_some()
        {
            self.touched = self.mono;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Home {
    Bound,
    Switched,
    Unbound,
    Shared,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Order {
    Never,
    During,
    Delivered,
    Started,
    Completed,
    Twice,
    Raced,
    Again,
    Late,
}

#[derive(Clone, Copy, Debug)]
struct Case {
    home: Home,
    new_file: bool,
    prior: bool,
    old_skew: i64,
    new_skew: i64,
    sample: bool,
    write: bool,
    text: Option<&'static str>,
    order: Order,
    fast: bool,
    steps: (i64, i64),
}

impl Case {
    fn run(self, task: AgentTask) -> bool {
        use Order::*;
        let mut w = World::new(task, self.home == Home::Shared, self.sample);
        w.has_text = self.text.is_some();
        w.step = self.steps.0;
        if matches!(self.home, Home::Bound | Home::Switched) {
            let primary = w.file();
            w.start(primary, "first", "the first thing", 0);
            w.wait(1_000);
            w.report(primary, "first", false);
            w.pane(false);
            w.wait(5_000);
        }
        let old = if self.home == Home::Bound {
            0
        } else {
            w.file()
        };
        let text = self.text.unwrap_or(SENT);
        if self.prior {
            w.reserve(text);
            w.wait(50);
            w.deliver();
        } else if self.text == Some(SENT) {
            w.task.prompt = SENT.into();
        }
        w.pane(true);
        w.wait(100);
        w.start(old, "old", text, self.old_skew);
        w.wait(6_000);
        if !self.write {
            w.append(old);
        }
        w.pane(false);
        w.notices.clear();
        w.step = 0;
        w.reserve(SENT);
        if self.write {
            w.append(old);
        }
        w.step = self.steps.1;
        w.wait(50);
        let order = self.order;
        if matches!(order, During | Twice) {
            w.report(old, "old", false);
        }
        if !self.fast {
            w.deliver();
            w.wait(50);
            w.pane(false);
            if matches!(order, Delivered | Raced | Again) {
                w.report(old, "old", order == Raced);
            }
            w.wait(100);
        }
        let new = if self.new_file { w.file() } else { old };
        w.start(new, "new", SENT, self.new_skew);
        if self.fast {
            w.wait(50);
        } else {
            w.wait(1_000);
            if order == Started {
                w.report(old, "old", false);
            }
            w.wait(7_000);
        }
        let ended = w.mono;
        w.append(new);
        w.pane(false);
        w.wait(100);
        w.report(new, "new", false);
        if self.fast {
            w.deliver();
            if matches!(order, Started | Delivered | Raced | Again) {
                w.report(old, "old", order == Raced);
            }
        }
        if matches!(order, Completed | Twice) {
            w.wait(1_000);
            w.report(old, "old", false);
        }
        w.wait(20_000);
        if matches!(order, Again | Late) {
            w.report(old, "old", false);
            w.wait(20_000);
        }
        assert_eq!(w.notices.len(), 1, "{self:?} {:?}", w.notices);
        let (at, who) = &w.notices[0];
        assert!(
            *at >= ended && who.as_deref().is_none_or(|turn| turn == "new"),
            "{self:?} {:?}",
            w.notices
        );
        assert_eq!(w.task.state, AgentState::Idle, "{self:?}");
        assert!(w.binding.matches(&new.to_string(), "new"), "{self:?}");
        who.is_none()
    }
}

// Decode a mixed-radix index so every combination runs exactly once.
fn case(mut n: usize) -> Case {
    use Home::*;
    use Order::*;
    let mut next = |radix: usize| {
        let digit = n % radix;
        n /= radix;
        digit
    };
    const FUTURE: i64 = 365 * 24 * HOUR;
    Case {
        home: [Bound, Switched, Unbound, Shared][next(4)],
        new_file: next(2) == 1,
        prior: next(2) == 1,
        old_skew: [0, FUTURE][next(2)],
        new_skew: [0, -24 * HOUR, FUTURE][next(3)],
        sample: next(2) == 1,
        write: next(2) == 1,
        text: [Some("an earlier thing"), Some(SENT), None][next(3)],
        order: [
            Never, During, Delivered, Started, Completed, Twice, Raced, Again, Late,
        ][next(9)],
        fast: next(2) == 1,
        steps: [(0, 0), (HOUR, 0), (0, -3_000), (0, HOUR)][next(4)],
    }
}

#[test]
fn every_order_of_reports_files_and_clocks_ends_the_new_turn_once() {
    let first = task();
    let start = std::time::Instant::now();
    let quiet = (0..82_944).filter(|&i| case(i).run(first.clone())).count();
    eprintln!("82,944 orders in {:?}, {quiet} quiet ends", start.elapsed());
    assert_eq!(quiet, 36_576);
}
