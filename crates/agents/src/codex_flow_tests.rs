//! Ordinary use and the external flow counter share the order test's clock and poll.
use super::*;

#[derive(Default, Debug)]
struct Count {
    turns: usize,
    finished: usize,
    missed: usize,
    wrong: usize,
    twice: usize,
    quiet: usize,
    longest_ms: i64,
    failures: Vec<String>,
}

impl World {
    fn turn(&mut self, index: usize, id: &str, text: &str, stopped: bool) -> bool {
        self.start(index, id, text, 0);
        self.wait(2_000);
        let shown = self.task.state == AgentState::Running;
        self.wait(18_000);
        self.pane(false);
        if !stopped {
            self.append(index);
            self.wait(300);
            self.report(index, id, false);
        }
        shown
    }

    fn restart(&mut self) {
        fn reload<T: Serialize + serde::de::DeserializeOwned>(value: &T) -> T {
            serde_json::from_slice(&serde_json::to_vec(value).expect("save")).expect("restart")
        }
        self.binding = reload(&self.binding);
        self.task = reload(&self.task);
        self.pane(false);
        self.wait(1_000);
    }
}

fn flow(
    id: &str,
    reported: bool,
    shared: bool,
    sampled: bool,
    steps: &str,
    count: &mut Count,
) -> String {
    let mut w = World::new(task(), shared, sampled);
    let primary = w.file();
    w.turn(primary, "first", "the first thing", !reported);
    w.wait(30_000);
    let mut here = Some(primary);
    let mut previous = None;
    if steps.contains("older") {
        w.step -= 5_000_000;
        let old = w.file();
        w.start(old, "earlier", "previous", 0);
        w.pane(false);
        w.step += 5_000_000;
        previous = Some(old);
    }
    let mut result = String::new();
    let mut quiet_on = None;
    for (i, step) in steps.split_whitespace().enumerate() {
        let stopped = step.ends_with('!');
        let action = step.trim_end_matches('!');
        match action {
            "restart" => {
                w.restart();
                continue;
            }
            "new" => {
                previous = here.take().or(previous);
                w.pane(false);
                continue;
            }
            "back" | "older" => {
                std::mem::swap(&mut here, &mut previous);
            }
            _ => {}
        }
        let text = if let Some(text) = action.strip_prefix("send:") {
            w.reserve(text);
            w.wait(50);
            w.deliver();
            w.wait(100);
            text
        } else {
            assert!(matches!(action, "hand" | "back" | "older"));
            "typed by hand"
        };
        let index = *here.get_or_insert_with(|| w.file());
        let turn = format!("turn-{i}");
        w.notices.clear();
        let end = w.mono + 20_000;
        let shown = w.turn(index, &turn, text, stopped);
        if quiet_on == Some(index) {
            assert!(shown, "{id} step {i} not shown after quiet end");
        }
        w.wait(15_000);
        count.turns += 1;
        count.finished += usize::from(!stopped);
        let mut own = 0;
        let mut wrong = 0;
        quiet_on = None;
        for (at, who) in &w.notices {
            if stopped || *at < end || who.as_ref().is_some_and(|name| name != &turn) {
                wrong += 1;
                continue;
            }
            own += 1;
            count.longest_ms = count.longest_ms.max(*at - end);
            if who.is_none() {
                count.quiet += 1;
                quiet_on = Some(index);
            }
        }
        if wrong > 0 || own != usize::from(!stopped) {
            count.failures.push(format!("{id}/{}", i + 1));
        }
        count.wrong += wrong;
        count.missed += usize::from(!stopped && own == 0);
        count.twice += usize::from(own > 1);
        result.push(if own == 0 {
            '-'
        } else if quiet_on.is_some() {
            'Q'
        } else {
            'R'
        });
    }
    result
}

fn count_rows(rows: &str) -> Count {
    let mut count = Count::default();
    for line in rows.lines() {
        let fields: Vec<_> = line.split('\t').collect();
        let [id, first, folder, sample, steps] = fields[..] else {
            panic!("flow fields")
        };
        flow(
            id,
            first == "reported",
            folder == "shared",
            sample == "sampled",
            steps,
            &mut count,
        );
    }
    count
}

#[test]
fn ordinary_flows_announce_every_finished_turn_once() {
    // R report, Q quiet box, - interrupted. Columns are sampled own/shared, missed own/shared.
    let mut count = Count::default();
    let mut cases = 0;
    for (reported, steps, expected) in [
        (true, "send:A", ["R"; 4]),
        (true, "send:A send:A", ["RR"; 4]),
        (true, "send:A hand", ["RR"; 4]),
        (true, "send:A new hand", ["RR"; 4]),
        (true, "send:A older", ["RR"; 4]),
        (true, "send:A!", ["-"; 4]),
        (true, "send:A! hand", ["-R"; 4]),
        (true, "send:A! new hand", ["-Q"; 4]),
        (true, "send:A! older", ["-R", "-R", "-Q", "-Q"]),
        (true, "send:A! new hand hand", ["-QR"; 4]),
        (true, "send:A! older hand", ["-RR", "-RR", "-QR", "-QR"]),
        (true, "new send:A", ["R"; 4]),
        (true, "new send:A send:A", ["RR"; 4]),
        (true, "new send:A hand", ["RR"; 4]),
        (false, "send:A", ["R"; 4]),
        (false, "send:A send:A", ["RR"; 4]),
        (false, "new send:A", ["R"; 4]),
        (false, "send:A! hand", ["-R", "-R", "-R", "-Q"]),
        (false, "send:A! new hand", ["-Q"; 4]),
        (true, "send:A new send:A", ["RQ"; 4]),
        (true, "send:A! new send:A", ["-Q"; 4]),
        (false, "send:A new send:A", ["RQ"; 4]),
        (true, "send:A! new hand restart hand", ["-QR"; 4]),
    ] {
        for (i, want) in expected.into_iter().enumerate() {
            let actual = flow(steps, reported, i % 2 == 1, i < 2, steps, &mut count);
            assert_eq!(actual, want, "{steps} reported={reported} column={i}");
            cases += 1;
        }
    }
    assert_eq!((cases, count.quiet), (92, 33));
    assert!(count.failures.is_empty(), "{count:?}");
    let form = count_rows(include_str!("../tests/fixtures/waiting/form/flows.tsv"));
    assert_eq!(
        (form.turns, form.finished, form.quiet),
        (10, 8, 2),
        "{form:?}"
    );
    assert!(form.failures.is_empty(), "{form:?}");
}

#[test]
fn regression_v110_flows_announce_every_finished_turn_once() {
    let rows = include_str!("../tests/fixtures/waiting/v110/flows.tsv");
    assert_eq!(rows.lines().count(), 60);
    let count = count_rows(rows);
    assert_eq!((count.turns, count.finished), (181, 166));
    assert!(count.failures.is_empty(), "{count:?}");
}

#[test]
#[ignore]
fn count_unseen_flows() {
    let dir = PathBuf::from(std::env::var_os("DEVBOX_UNSEEN").expect("DEVBOX_UNSEEN"));
    let rows = std::fs::read_to_string(dir.join("flows.tsv")).expect("flows");
    assert_eq!(rows.lines().count(), 60);
    let count = count_rows(&rows);
    println!("{count:?}");
    assert!(count.failures.is_empty());
}
