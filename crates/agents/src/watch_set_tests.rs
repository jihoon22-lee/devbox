use super::{
    AgentState, InstructionDelivery, builtin_patterns, matches_waiting, task, waiting_history_rows,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
};
const TOOLS: [(&str, usize); 5] = [
    ("codex", 168),
    ("antigravity", 84),
    ("claude", 48),
    ("opencode", 30),
    ("pi", 30),
];
const NEW: [&str; 4] = ["row-above-box", "row-in-history", "half-drawn", "narrow"];
fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/waiting")
}

fn unseen() -> PathBuf {
    std::env::var_os("DEVBOX_UNSEEN")
        .expect("DEVBOX_UNSEEN")
        .into()
}

struct Screen {
    id: String,
    tool: String,
    shape: String,
    box_type: String,
    task: String,
    history: String,
    screen: String,
    waiting: bool,
}

fn parse(line: &str, n: usize, old: bool) -> Result<Screen, (usize, &'static str)> {
    let row: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(line).map_err(|_| (n, "json"))?;
    let text = |key: &'static str| {
        row.get(key)
            .and_then(|v| v.as_str())
            .filter(|s| matches!(key, "history" | "screen") || !s.trim().is_empty())
            .ok_or((n, key))
    };
    let id = text("id")?;
    let tool = text("tool")?;
    if !TOOLS.iter().any(|&(t, _)| tool == t) {
        return Err((n, "tool"));
    }
    let shape = text(if old { "scenario" } else { "shape" })?;
    let (box_type, state, history) = if old {
        ("none", "idle", "")
    } else {
        text("version")?;
        text("why")?;
        let width = row
            .get("width")
            .and_then(|v| v.as_u64())
            .filter(|w| *w > 0)
            .ok_or((n, "width"))?;
        if shape == "narrow" && !matches!(width, 40 | 60) {
            return Err((n, "width"));
        }
        let b = text("box")?;
        if !(b == "none" || tool == "codex" && matches!(b, "ruled" | "plain")) {
            return Err((n, "box"));
        }
        let state = text("task")?;
        if !(matches!(state, "running" | "idle") || state == "first" && tool == "antigravity") {
            return Err((n, "task"));
        }
        (b, state, text("history")?)
    };
    let screen = text("screen")?;
    let waiting = row
        .get("waiting")
        .and_then(|v| v.as_bool())
        .ok_or((n, "waiting"))?;
    if !old && row.len() != 11 {
        return Err((n, "json"));
    }
    Ok(Screen {
        id: id.into(),
        tool: tool.into(),
        shape: shape.into(),
        box_type: box_type.into(),
        task: state.into(),
        history: history.into(),
        screen: screen.into(),
        waiting,
    })
}

fn read(dir: &Path, file: &str) -> Vec<Screen> {
    let mut ids = HashSet::new();
    std::fs::read_to_string(dir.join(file))
        .expect("screens")
        .lines()
        .enumerate()
        .map(|(i, line)| {
            let row = parse(line, i + 1, file != "screens.jsonl")
                .unwrap_or_else(|(n, c)| panic!("{n} {c}"));
            assert!(ids.insert(row.id.clone()), "{} id", i + 1);
            row
        })
        .collect()
}

fn capture(row: &Screen) -> String {
    let mut job = task();
    job.profile = row.tool.clone();
    if row.task == "idle" {
        job.state = AgentState::Idle
    }
    if row.task == "first" {
        job.prompt = "sample".into();
        job.first_instruction = Some(crate::model::FirstInstruction {
            delivery: InstructionDelivery::Queued,
            at_ms: 0,
            reason: None,
        });
    }
    let mut lines: Vec<_> = row
        .history
        .lines()
        .rev()
        .take(waiting_history_rows(&job) as usize)
        .collect();
    lines.reverse();
    lines.push(&row.screen);
    lines.join("\n")
}
#[derive(Default)]
struct Counts {
    total: [usize; 4],
    misses: Vec<String>,
}

fn ratio(a: usize, b: usize) -> String {
    if b == 0 {
        "-".into()
    } else {
        format!("{:.5}", a as f64 / b as f64)
    }
}

fn count(rows: &[Screen]) -> Counts {
    let mut patterns = HashMap::new();
    let mut groups = BTreeMap::new();
    let mut result = Counts::default();
    for row in rows {
        let rules = patterns
            .entry(&row.tool)
            .or_insert_with(|| builtin_patterns(&row.tool));
        let actual = matches_waiting(rules, &capture(row));
        let i = match (actual, row.waiting) {
            (true, true) => 0,
            (true, false) => 1,
            (false, true) => 2,
            (false, false) => 3,
        };
        if actual != row.waiting {
            result.misses.push(row.id.clone())
        }
        result.total[i] += 1;
        groups.entry(row.tool.as_str()).or_insert([0; 4])[i] += 1;
        if row.tool == "codex" {
            groups.entry(row.box_type.as_str()).or_insert([0; 4])[i] += 1
        }
    }
    groups.insert("total", result.total);
    for (name, [tp, fp, miss, tn]) in groups {
        eprintln!(
            "{name} tp={tp} fp={fp} fn={miss} tn={tn} precision={} recall={}",
            ratio(tp, tp + fp),
            ratio(tp, tp + miss)
        );
    }
    result.misses.sort();
    eprintln!("misses {:?}", result.misses);
    result
}

#[test]
fn the_fixed_screens_keep_their_answers() {
    let rows = read(&fixtures(), "fixed.jsonl");
    assert_eq!(rows.len(), 149);
    assert!(count(&rows).misses.is_empty());
}

#[test]
fn regression_screens_are_judged_as_labelled() {
    const KNOWN_MISSES: [&str; 0] = [];
    let rows = read(&fixtures(), "regression.jsonl");
    assert_eq!(rows.len(), 264);
    assert_eq!(count(&rows).misses, KNOWN_MISSES);
}

#[test]
fn regression_v110_screens_keep_their_verdicts() {
    // The former misses may improve independently. No other answer may regress.
    const PREVIOUS_MISSES: &[&str] = &[
        "claude-claude-history-03",
        "claude-claude-history-06",
        "claude-half-drawn-01",
        "claude-half-drawn-02",
        "claude-half-drawn-03",
        "claude-row-above-box-05",
        "claude-row-above-box-06",
        "codex-codex-modal-05",
        "opencode-half-drawn-01",
        "opencode-half-drawn-02",
        "pi-half-drawn-01",
        "pi-half-drawn-02",
        "pi-half-drawn-03",
    ];
    let rows = read(&fixtures().join("v110"), "screens.jsonl");
    assert_eq!(rows.len(), 360);
    let result = count(&rows);
    for id in &result.misses {
        assert!(PREVIOUS_MISSES.contains(&id.as_str()), "new error: {id}");
    }
    let [tp, fp, missed, _] = result.total;
    assert!(100 * tp >= 98 * (tp + fp), "precision");
    assert!(100 * tp >= 98 * (tp + missed), "recall");
    for (form, required) in [("plain", 100), ("ruled", 98)] {
        let mut right = 0;
        let mut total = 0;
        for row in rows
            .iter()
            .filter(|row| row.waiting && row.box_type == form)
        {
            total += 1;
            right += usize::from(!result.misses.contains(&row.id));
        }
        assert!(total > 0 && 100 * right >= required * total, "{form}");
    }
}

#[test]
fn a_wrapped_picker_owns_the_composer_only_until_the_tool_moves_on() {
    let modal = "  Implement this plan?\n    › 1. Yes, implement this plan\n         Switch to Default\n         and start coding\n    2. Yes, clear context and implement\n         Fresh thread with this plan\n    3. No, stay in Plan mode\n         Continue planning\n    enter select · esc back";
    let codex = builtin_patterns("codex");
    for draft in ["Ask", "Ask\n  one\n  two\n  three\n  four\n  five"] {
        let editor = format!("────────────\n› {draft}\n────────────\n  engine · /test");
        assert!(matches_waiting(&codex, &format!("{modal}\n\n{editor}")));
        assert!(!matches_waiting(
            &codex,
            &format!("{modal}\nworking\n{editor}")
        ));
    }
}

#[test]
fn a_numbered_codex_request_and_a_hint_in_the_reply_are_not_a_picker() {
    let codex = builtin_patterns("codex");
    let reply = "› 1. 단축키를 알려줘\n• 마지막 줄의 표시입니다";
    let picker = super::screen(include_str!(
        "../tests/fixtures/codex-0.166.0/decision-plan.txt"
    ));
    for editor in [
        "────────────\n› Ask\n────────────\n  model · /test",
        "› Ask\n  model · /test",
        "› Ask\n  ? for shortcuts",
    ] {
        // The same reply followed by the entire selection still has to block Enter.
        assert!(matches_waiting(
            &codex,
            &format!("{reply}\n{picker}\n{editor}")
        ));
        let quoted = format!("{reply}\n  enter select · esc back\n{editor}");
        assert!(!matches_waiting(&codex, &quoted), "{editor}");
    }
}

#[test]
fn a_reply_to_the_left_of_a_centered_codex_picker_does_not_end_it() {
    let row = read(&fixtures().join("v110"), "screens.jsonl")
        .into_iter()
        .find(|row| row.id == "codex-codex-modal-05")
        .expect("centered plan picker");
    let pane = capture(&row);
    let codex = builtin_patterns("codex");
    assert!(matches_waiting(&codex, &pane));
    // Only the blank row between choice 3 and the indented footer changes.
    let background = pane.replacen("with the model\n\n", "with the model\n• OK\n", 1);
    assert_ne!(background, pane);
    assert!(matches_waiting(&codex, &background));
    let choice = "                   2. Yes, clear";
    let overlay = background.replacen(choice, "› hi               2. Yes, clear", 1);
    assert_ne!(overlay, background);
    assert!(matches_waiting(&codex, &overlay));
}

// Check every prefix between two visible landmarks, including a pause at a row
// boundary where the terminal may omit padding and trailing spaces.
fn assert_redrawing_until(
    tool: &str,
    pane: &str,
    first: &str,
    complete: &str,
    reason: &'static str,
    editor: &str,
) {
    let patterns = builtin_patterns(tool);
    let start = pane.find(first).expect("first visible marker") + first.len();
    let end = pane.find(complete).expect("complete prompt") + complete.len();
    assert!(start < end);
    for (offset, _) in pane[start..end].char_indices() {
        let shown = pane[..start + offset].trim_end();
        assert!(patterns.redrawing(shown), "{tool} at +{offset}");
        assert_eq!(
            super::match_waiting_reason(&patterns, shown),
            Some(Some(reason)),
            "{tool} at +{offset}"
        );
    }
    for shown in [&pane[..end], pane] {
        assert!(!patterns.redrawing(shown), "{tool}");
        assert_eq!(
            super::match_waiting_reason(&patterns, shown),
            Some(Some(reason))
        );
    }
    for old in [&pane[..start], &pane[..end], pane] {
        let resumed = format!("{old}\n{editor}");
        assert!(!patterns.redrawing(&resumed), "{tool}");
        assert!(!matches_waiting(&patterns, &resumed), "{tool}");
    }
}

#[test]
fn pi_blocks_enter_from_the_first_arrow_in_its_trust_picker() {
    let pane = super::screen(include_str!("../tests/fixtures/pi-1.3.0/trust.txt"));
    let pi = builtin_patterns("pi");
    for quoted in [
        "→ Trus",
        "Trust project folder?\n────────────\n→ Trus",
        "Trust project folder?\n→ Trus\nReply finished",
    ] {
        assert!(!matches_waiting(&pi, quoted), "{quoted}");
    }
    assert_redrawing_until(
        "pi",
        pane,
        "→",
        "Do not trust (this session only)",
        crate::family_patterns::REASON_TRUST,
        "────────────\n\n────────────\n  model",
    );
}

#[test]
fn opencode_blocks_enter_from_the_shell_frame_before_the_hint() {
    let pane = super::screen(include_str!(
        "../tests/fixtures/opencode-1.19.3/shell-mode.txt"
    ));
    let opencode = builtin_patterns("opencode");
    for quoted in [
        "┃  Shell",
        "┃  S",
        "┃  Build\n╹▀",
        "┃  Shell\n╹▀\n  tab agents  ctrl+p commands",
    ] {
        assert!(!matches_waiting(&opencode, quoted), "{quoted}");
    }
    let repaint = "┃  Shell\n╹▀▀▀▀▀\n  tab agents\n  esc exit she";
    assert!(opencode.redrawing(repaint));
    assert!(matches_waiting(&opencode, repaint));
    assert_redrawing_until(
        "opencode",
        pane,
        "┃  S",
        "esc exit shell mode",
        crate::family_patterns::REASON_SHELL,
        "┃  Build\n╹▀▀▀▀▀\n  tab agents  ctrl+p commands",
    );
}

#[test]
fn pi_blocks_enter_through_the_last_trust_choice() {
    let pane = super::screen(include_str!("../tests/fixtures/pi-1.3.0/trust.txt"));
    let before_decline = pane.split_once("\n   Do not trust").expect("choices").0;
    let pi = builtin_patterns("pi");
    for omitted in ["Trust project folder?", "→ Trust", "→ "] {
        let quoted = before_decline.replace(omitted, "");
        assert!(!pi.redrawing(&quoted), "{omitted}");
        assert!(!matches_waiting(&pi, &quoted), "{omitted}");
    }
    for label in ["Trust parent folder", "Trust (this session only)"] {
        let moved = before_decline
            .replace("→ Trust", "  Trust")
            .replace(&format!("   {label}"), &format!(" → {label}"));
        assert!(pi.redrawing(&moved), "{label}");
        assert!(matches_waiting(&pi, &moved), "{label}");
    }
    assert_redrawing_until(
        "pi",
        pane,
        "→ Trust",
        "Do not trust (this session only)",
        crate::family_patterns::REASON_TRUST,
        "────────────\n\n────────────\n  model",
    );
}

#[test]
fn opencode_blocks_enter_from_esc_exit_until_the_shell_hint_is_complete() {
    let pane = super::screen(include_str!(
        "../tests/fixtures/opencode-1.19.3/shell-mode.txt"
    ));
    let opencode = builtin_patterns("opencode");
    for quoted in [
        "esc exit",
        "┃  Shell\n  esc exit",
        "┃  Build\n╹▀▀▀▀▀\n  esc exit",
    ] {
        assert!(!opencode.redrawing(quoted), "{quoted}");
        assert!(!matches_waiting(&opencode, quoted), "{quoted}");
    }
    assert_redrawing_until(
        "opencode",
        pane,
        "esc exit",
        "esc exit shell mode",
        crate::family_patterns::REASON_SHELL,
        "┃  Build\n╹▀▀▀▀▀\n  tab agents  ctrl+p commands",
    );
}

#[test]
fn a_partial_picker_needs_its_own_context_and_a_followup_sample() {
    for (tool, screen, quoted) in [
        (
            "claude",
            " Accessing workspace:\n /tmp/example\n ❯ No, exit\n   Yes, I trust",
            " ❯ No, exit\n   Yes, I trust",
        ),
        (
            "pi",
            "Trust project folder?\n /tmp/example\n → Trust\n Trust parent f",
            "→ Trust\nTrust parent f",
        ),
        (
            "opencode",
            "┃ git status\n┃ Shell\n╹▀▀▀▀▀\n esc exit she",
            "┃ Build\n╹▀▀▀▀▀\n esc exit she",
        ),
    ] {
        let patterns = builtin_patterns(tool);
        assert!(patterns.redrawing(screen), "{tool}");
        assert!(matches_waiting(&patterns, screen), "{tool}");
        assert!(!patterns.redrawing(quoted), "{tool}");
        assert!(!matches_waiting(&patterns, quoted), "{tool}");
    }
}

#[test]
#[ignore]
fn count_unseen_screens() {
    count(&read(&unseen(), "screens.jsonl"));
}

#[test]
#[ignore]
fn unseen_screens_have_the_agreed_form() {
    let rows = read(&unseen(), "screens.jsonl");
    let old = read(&fixtures(), "regression.jsonl");
    let mut families = BTreeMap::new();
    for r in &old {
        families.insert((r.tool.as_str(), r.shape.as_str()), (r.waiting, 0));
    }
    let mut boxes = BTreeMap::new();
    let mut new = BTreeMap::new();
    let mut tools = BTreeMap::new();
    for (i, r) in rows.iter().enumerate() {
        let n = i + 1;
        let limit = TOOLS
            .iter()
            .find(|(tool, _)| *tool == r.tool)
            .expect("validated tool")
            .1
            / 2;
        let tool_count = tools.entry((&r.tool, r.waiting)).or_insert(0);
        *tool_count += 1;
        assert!(*tool_count <= limit, "{n} tool");
        if NEW.contains(&r.shape.as_str()) {
            let total = new.entry((&r.shape, r.waiting)).or_insert(0);
            *total += 1;
            assert!(*total <= 12, "{n} waiting");
        } else {
            let (expected, total) = families
                .get_mut(&(r.tool.as_str(), r.shape.as_str()))
                .unwrap_or_else(|| panic!("{n} shape"));
            assert!(r.waiting == *expected, "{n} waiting");
            *total += 1;
            assert!(*total <= 6, "{n} shape");
        }
        if r.box_type != "none" {
            let (_, balance) = boxes.entry(&r.shape).or_insert((n, 0));
            *balance += if r.box_type == "plain" { 1 } else { -1 };
        }
    }
    // The group limits sum to 360, so a full set fills each group.
    assert!(rows.len() == 360, "{} id", rows.len() + 1);
    for (n, balance) in boxes.values() {
        assert!(*balance == 0, "{n} box")
    }
}

fn flow(line: &str, n: usize) -> (&str, bool, bool) {
    let mut fields = line.split('\t');
    let id = fields.next().expect("id");
    assert!(!id.trim().is_empty(), "{n} id");
    assert!(
        matches!(fields.next(), Some("reported" | "lost")),
        "{n} first"
    );
    assert!(
        matches!(fields.next(), Some("own" | "shared")),
        "{n} folder"
    );
    assert!(
        matches!(fields.next(), Some("sampled" | "missed")),
        "{n} sample"
    );
    let steps: Vec<_> = fields.next().unwrap_or_default().split(' ').collect();
    assert!(
        fields.next().is_none() && (2..=6).contains(&steps.len()),
        "{n} steps"
    );
    let mut sent = HashSet::new();
    let mut previous = HashSet::<&str>::new();
    let mut repeat = false;
    let mut stopped = false;
    for step in steps {
        stopped |= step.ends_with('!');
        match step {
            "hand" | "hand!" | "back" | "restart" => {}
            "new" => previous.extend(sent.drain()),
            _ => {
                let label = step
                    .trim_end_matches('!')
                    .strip_prefix("send:")
                    .unwrap_or_default();
                assert!(
                    label.len() == 1
                        && label.as_bytes()[0].is_ascii_uppercase()
                        && !step.ends_with("!!"),
                    "{n} steps"
                );
                repeat |= previous.contains(label);
                sent.insert(label);
            }
        }
    }
    (id, repeat, stopped)
}

fn flows(dir: &Path) -> (usize, usize, usize) {
    let data = std::fs::read_to_string(dir.join("flows.tsv")).expect("flows");
    let mut ids = HashSet::new();
    let (mut repeats, mut stops) = (0, 0);
    for (i, line) in data.lines().enumerate() {
        let (id, repeat, stop) = flow(line, i + 1);
        assert!(ids.insert(id), "{} id", i + 1);
        repeats += usize::from(repeat);
        stops += usize::from(stop);
        assert!(repeats <= 15 && stops <= 15, "{} steps", i + 1);
    }
    (ids.len(), repeats, stops)
}

#[test]
#[ignore]
fn unseen_flows_have_the_agreed_form() {
    let (total, repeats, stops) = flows(&unseen());
    assert!(total == 60, "{} id", total + 1);
    assert!(repeats == 15 && stops == 15, "61 steps");
}

#[test]
fn the_count_reads_the_agreed_form() {
    assert_eq!(flows(&fixtures().join("form")), (4, 1, 2));
    let mut rows = read(&fixtures().join("form"), "screens.jsonl");
    assert_eq!(capture(&rows[1]), "Starting up\nLoading workspace");
    let result = count(&rows);
    assert_eq!(result.total, [1, 0, 0, 4]);
    rows[0].waiting = false;
    assert_eq!(count(&rows).misses, ["confirm"]);
    assert_eq!(
        parse(r#"{"id":"abc","tool":"wrong"}"#, 2, false).err(),
        Some((2, "tool"))
    );
    assert_eq!(parse("{}", 3, false).err(), Some((3, "id")));
}

#[path = "watch_composer_tests.rs"]
mod composer_tests;
