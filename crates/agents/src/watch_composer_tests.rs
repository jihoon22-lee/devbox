//! A family may ignore quoted choices only when the input area is intact.
use super::{builtin_patterns, capture, fixtures, matches_waiting, read};
use crate::watch::{WaitingRule, match_waiting_reason, tests::screen};

const RULE: &str = "────────────";
const QUOTE: &str = "  1. Yes, proceed (y)";
const BOXES: [(&str, &str, &str); 4] = [
    (
        "claude",
        "Try ! for shell mode",
        "────────────\n❯\u{a0}\n────────────\n  ? for shortcuts",
    ),
    (
        "codex",
        QUOTE,
        "────────────\n›\n────────────\n  model · /owned",
    ),
    (
        "pi",
        "Do not trust\nDo not trust (this session only)",
        "────────────\n\n────────────\n  model",
    ),
    (
        "opencode",
        "  esc exit shell mode",
        "  ┃ message\n  ╹▀▀▀▀▀▀\n  tab agents",
    ),
];

#[test]
fn output_that_repeats_a_prompt_row_above_an_intact_composer_is_not_waiting() {
    for (tool, quoted, composer) in BOXES {
        let rules = builtin_patterns(tool);
        assert!(
            !matches_waiting(&rules, &format!("{quoted}\n{composer}")),
            "{tool}"
        );
    }
    let claude = builtin_patterns("claude");
    for marker in [">", ">\t", "❯ ", "❯\u{a0}"] {
        assert!(!matches_waiting(
            &claude,
            &format!("{RULE}\n{marker}\n{RULE}\n  ! for shell mode")
        ));
    }
    let codex = builtin_patterns("codex");
    let mut checked = 0;
    for row in read(&fixtures(), "regression.jsonl") {
        if row.id == "claude-history-d" || row.id.starts_with("codex-quote-near-") {
            let patterns = if row.tool == "codex" { &codex } else { &claude };
            assert!(!matches_waiting(patterns, &capture(&row)), "{}", row.id);
            checked += 1;
        }
    }
    assert_eq!(checked, 7);
}

#[test]
fn the_same_rows_wait_without_the_composer() {
    for (tool, quoted, _) in BOXES {
        let rules = builtin_patterns(tool);
        for tail in ["", "›", "────────────\n›\n──────────\n  model · /owned"]
        {
            assert!(
                matches_waiting(&rules, &format!("{quoted}\n{tail}")),
                "{tool}"
            );
        }
    }
    let claude = builtin_patterns("claude");
    assert!(matches_waiting(
        &claude,
        &format!("! for shell mode\n{RULE}\n❯draft\n{RULE}")
    ));
    let pi = builtin_patterns("pi");
    assert!(matches_waiting(
        &pi,
        &format!("{}\n{RULE}\n\n{RULE}", BOXES[2].1)
    ));
    let opencode = builtin_patterns("opencode");
    assert!(matches_waiting(&opencode, "esc exit shell mode\n╹▀▀▀▀▀"));
}

// Remove only the rules framing a › input row. Leave dialogs and shell mode intact.
fn plain(capture: &str) -> String {
    let mut rows: Vec<_> = capture.lines().collect();
    let rule =
        |line: &str| line.starts_with("────────") && line.trim_end().chars().all(|c| c == '─');
    if let Some(i) = rows
        .windows(3)
        .rposition(|r| rule(r[0]) && r[1].starts_with('›') && rule(r[2]))
    {
        rows[i] = "";
        rows[i + 2] = "";
    }
    rows.join("\n")
}

fn centered_codex_plan() -> String {
    let row = read(&fixtures().join("v110"), "screens.jsonl")
        .into_iter()
        .find(|row| row.id == "codex-codex-modal-05")
        .expect("centered plan picker");
    capture(&row)
}

#[test]
fn a_centered_codex_picker_can_share_its_choice_and_footer_rows_with_the_reply() {
    let codex = builtin_patterns("codex");
    let pane = centered_codex_plan();
    let choice = "                 › 1.";
    let footer = "                   enter select";
    let selected = pane.replacen(choice, "• OK             › 1.", 1);
    let hint = pane.replacen(footer, "• OK               enter select", 1);
    let both = selected.replacen(footer, "› hi               enter select", 1);
    for overlay in [selected, hint, both] {
        assert_ne!(overlay, pane);
        for shown in [&overlay, &plain(&overlay)] {
            assert_eq!(
                match_waiting_reason(&codex, shown),
                Some(Some(crate::family_patterns::REASON_CHOICE)),
                "{shown}"
            );
        }
    }
}

#[test]
fn a_centered_codex_picker_stays_active_with_wide_text_on_either_row() {
    let codex = builtin_patterns("codex");
    let pane = centered_codex_plan();
    let choice = "                 › 1.";
    let footer = "                   enter select";
    let overlays = [
        pane.replacen(choice, "• 한글           › 1.", 1),
        pane.replacen(footer, "• 한글             enter select", 1),
        pane.replacen(choice, "› 🐱             › 1.", 1),
        pane.replacen(footer, "• A\u{301}                enter select", 1),
    ];
    assert_eq!(
        overlays.map(|shown| {
            assert_ne!(shown, pane);
            matches_waiting(&codex, &shown)
        }),
        [true; 4]
    );
}

#[test]
fn a_codex_picker_can_share_every_row_but_cannot_outlive_its_footer() {
    let codex = builtin_patterns("codex");
    let footer = "• 한글             enter select · esc back";
    let choice = "› 1. 예시        › 1. Yes, implement this plan";
    for picker in [
        format!("• 한글             Implement this plan?\n{choice}\n{footer}"),
        format!("› old              1. Yes\n• 한글           › 2. No\n{footer}"),
        format!("{choice}\n• 🐱               2. No\n{footer}"),
    ] {
        for editor in [BOXES[1].2, "› Ask\n  model · /test"] {
            assert!(matches_waiting(&codex, &format!("{picker}\n{editor}")));
            for reply in ["• Done", "• Done\n  enter select · esc back"] {
                assert!(!matches_waiting(
                    &codex,
                    &format!("{picker}\n{reply}\n{editor}")
                ));
            }
        }
    }
}

#[test]
fn quoted_codex_labels_in_the_reply_do_not_select_a_numbered_request() {
    let codex = builtin_patterns("codex");
    for quoted in [
        "› 1. 단축키를 알려줘\n• OK               enter select · esc back",
        "• The help shows › 1. Yes\n  enter select · esc back",
        "• OK             › 1. Yes\n  enter select · esc back",
        "› 1. 단축키를 알려줘\n• Reply\n  enter select · esc back",
        "• 인용           › 1. Yes\n  1. Yes\n  enter select · esc back",
        "› 1. 예시\n  2. 설명\n• OK               enter select · esc back",
        "  2. No\n────────────\n• Example    › 1. Yes\n  enter select · esc back",
    ] {
        let pane = format!("{quoted}\n{RULE}\n› Ask\n{RULE}\n  model · /test");
        assert!(!matches_waiting(&codex, &pane), "{quoted}");
    }
}

#[test]
fn a_new_codex_request_separates_quoted_hints_from_older_choices() {
    let codex = builtin_patterns("codex");
    let hint = "  enter select · esc back";
    for editor in [
        "────────────\n› Ask\n────────────\n  model · /test",
        "› Ask\n  model · /test",
    ] {
        for background in [
            "› hi          2. No",
            "› hi\n              2. No",
            "› hi\n• OK          2. No",
        ] {
            let overlay = format!("• OK        › 1. Yes\n{background}\n            {hint}");
            assert!(matches_waiting(&codex, &format!("{overlay}\n{editor}")));
        }
        for (old, reply) in [
            ("  2. 이전 답변의 목록", "• The help shows › 1. Yes"),
            (
                "                   2. 이전 답변의 목록",
                "• The help shows › 1. Yes",
            ),
            ("  Implement this plan?", "• The help shows › 1. Yes"),
            (
                "       › 1. Yes, implement this plan",
                "• 마지막 줄의 표시입니다",
            ),
        ] {
            for margin in ["", "                 "] {
                let pane = format!("{old}\n› 단축키 알려줘\n{reply}\n{margin}{hint}\n{editor}");
                assert!(!matches_waiting(&codex, &pane), "{pane}");
            }
        }
    }
}

#[test]
fn a_centered_codex_picker_keeps_focus_when_the_selection_moves_past_a_request() {
    let codex = builtin_patterns("codex");
    let margins = ["              ", "• OK          ", "• 한글        "];
    for editor in [BOXES[1].2, "› Ask\n  model · /test"] {
        for cursor in ["            › ", "• OK        › ", "• 한글      › "] {
            for other in margins {
                for hint in margins {
                    for (first, second) in [(cursor, other), (other, cursor)] {
                        let pane = format!(
                            "{first}1. Yes\n› hi\n{second}2. No\n{hint}enter select · esc back\n{editor}"
                        );
                        assert!(matches_waiting(&codex, &pane), "{pane}");
                    }
                }
            }
        }
        for (old, reply) in [
            (
                "                   2. 이전 목록",
                "• The help shows › 1. Yes",
            ),
            (
                "                   1. 이전 목록",
                "• The help shows › 2. No",
            ),
            ("  1. 이전 목록", "• OK             › 2. No"),
            ("              1. 이전 목록", "• OK             › 2. No"),
            (
                "                   3. 이전 목록",
                "• OK             › 2. No",
            ),
        ] {
            let pane = format!(
                "{old}\n› 단축키 알려줘\n{reply}\n                   enter select · esc back\n{editor}"
            );
            assert!(!matches_waiting(&codex, &pane), "{pane}");
        }
    }
}

#[test]
fn a_compact_opencode_frame_blocks_enter_from_the_first_shell_letter() {
    let opencode = builtin_patterns("opencode");
    for quoted in ["┃ S", "┃ Show", "┃ git status\n┃ Show"] {
        assert!(!opencode.redrawing(quoted), "{quoted}");
        assert!(!matches_waiting(&opencode, quoted), "{quoted}");
    }
    super::assert_redrawing_until(
        "opencode",
        "┃ git status\n┃ Shell\n╹▀▀▀▀▀\n  esc exit shell mode",
        "┃ S",
        "esc exit shell mode",
        crate::family_patterns::REASON_SHELL,
        "┃  Build\n╹▀▀▀▀▀\n  tab agents  ctrl+p commands",
    );
}

#[test]
fn a_compact_opencode_frame_can_show_shell_before_the_corner() {
    let opencode = builtin_patterns("opencode");
    let shell = "┃ git status\n┃ Shell";
    assert!(opencode.redrawing(shell));
    assert!(matches_waiting(&opencode, shell));
    for shown in [
        "┃ Shell",
        "┃ git status\n┃ Show",
        "┃ git status\n┃ Shell\nDone",
    ] {
        assert!(!matches_waiting(&opencode, shown), "{shown}");
    }
}

#[test]
fn claude_blocks_enter_from_the_first_focus_marker_in_its_trust_picker() {
    let pane = screen(include_str!("../tests/fixtures/claude-2.1.308/trust.txt"));
    let claude = builtin_patterns("claude");
    for quoted in [
        "❯ No, exit",
        "❯ No, exit\n   Y",
        "Accessing workspace:\n────────────\n❯",
        "Accessing workspace:\n ❯ No, exit\n   Yesterday",
    ] {
        assert!(!claude.redrawing(quoted), "{quoted}");
        assert!(!matches_waiting(&claude, quoted), "{quoted}");
    }
    let moved = pane.replace("❯ No, exit\n  ", "  No, exit\n ❯");
    let alternate = pane.replace("No, exit", "No, continue without these permissions");
    for (shown, complete) in [
        (pane, "Yes, I trust this folder"),
        (moved.as_str(), "Yes, I trust this folder"),
        (alternate.as_str(), "No, continue without these permissions"),
    ] {
        super::assert_redrawing_until(
            "claude",
            shown,
            "❯",
            complete,
            crate::family_patterns::REASON_TRUST,
            BOXES[0].2,
        );
    }
}

#[test]
fn the_codex_box_without_rules_hides_the_rows_above_it() {
    let rules = builtin_patterns("codex");
    for (set, n) in [("regression.jsonl", 144), ("fixed.jsonl", 126)] {
        let mut checked = 0;
        for row in read(&fixtures(), set)
            .into_iter()
            .filter(|r| r.tool == "codex")
        {
            assert_eq!(
                matches_waiting(&rules, &plain(&capture(&row))),
                row.waiting,
                "{}",
                row.id
            );
            checked += 1;
        }
        assert_eq!(checked, n);
    }
    for status in [
        "  ? for shortcuts",
        "  model · /owned",
        "  model · ~/owned",
        "  86% context left",
        "  model · Ready",
    ] {
        for draft in [
            "›",
            "› Draft",
            "› two\n  rows",
            "• Working (12s • esc to interrupt)\n› next",
        ] {
            let tail = format!("{RULE}\n{QUOTE}\n{draft}\n{status}");
            assert!(!matches_waiting(&rules, &tail), "{status} {draft}");
        }
    }
    for draft in ["/re", "@outline.md"] {
        assert!(matches_waiting(
            &rules,
            &format!("› {draft}\n  continued\n  model · /owned")
        ));
    }
    for status in [" ? for shortcuts", "  model only", "  Not Ready"] {
        assert!(matches_waiting(&rules, &format!("{QUOTE}\n›\n{status}")));
    }
}

#[test]
fn a_question_above_an_intact_box_is_waiting() {
    let rules = builtin_patterns("codex");
    for input in [BOXES[1].2, "›\n  model · /owned"] {
        for hint in [
            "  enter submit   ⌃] skip   ⇧→ main prompt",
            "  enter submit",
        ] {
            assert_eq!(
                match_waiting_reason(&rules, &format!("{hint}\n{input}")),
                Some(Some("질문 응답을 기다립니다"))
            );
        }
        assert!(!matches_waiting(
            &rules,
            &format!("• Return to the main prompt.\n{input}")
        ));
    }
}

#[test]
fn a_view_drawn_from_inside_the_composer_still_waits() {
    let codex = builtin_patterns("codex");
    for draft in [
        "/re",
        "@outline.md",
        "! git status",
        "?",
        "#item",
        "explain @outline.md",
        "use $skill",
        "two\n  @path",
    ] {
        for input in [format!("{RULE}\n› {draft}\n{RULE}"), format!("› {draft}")] {
            assert!(
                matches_waiting(
                    &codex,
                    &format!("  enter select · esc back\n{input}\n  model · /owned")
                ),
                "{draft}"
            );
        }
    }
    for tail in [
        "────────────\n! git status\n────────────\n  model · /owned",
        "────────────\n› Viewing sub-agent — direct input is disabled\n────────────",
        "────────────\n› text\n────────────\n  Side from main thread",
    ] {
        assert!(matches_waiting(&codex, tail));
    }
    assert!(matches_waiting(
        &builtin_patterns("opencode"),
        "┃ git status\n╹▀▀▀▀▀\n  esc exit shell mode"
    ));
    assert!(matches_waiting(
        &builtin_patterns("claude"),
        &format!("{RULE}\n! git status\n{RULE}\n  ! for shell mode")
    ));
}

#[test]
fn the_users_own_patterns_read_the_last_rows_whatever_the_composer() {
    let pattern = regex::Regex::new("owned question").expect("pattern");
    for (tool, _, input) in BOXES {
        let mut rules = builtin_patterns(tool);
        rules.tail.push(WaitingRule {
            regex: pattern.clone(),
            reason: None,
        });
        assert_eq!(
            match_waiting_reason(&rules, &format!("owned question\n{input}")),
            Some(None),
            "{tool}"
        );
        assert!(!matches_waiting(
            &rules,
            &format!("owned question\n1\n2\n3\n4\n5\n6\n{input}")
        ));
    }
}

#[test]
fn every_captured_screen_keeps_its_verdict() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut checked = 0;
    for dir in std::fs::read_dir(root).expect("fixtures") {
        let dir = dir.expect("version").path();
        if !dir.is_dir() {
            continue;
        }
        let name = dir.file_name().expect("directory").to_str().expect("name");
        let Some((family, _)) = name.split_once('-') else {
            continue;
        };
        let patterns = builtin_patterns(family);
        let mut full = patterns.clone();
        full.composer = None;
        for file in std::fs::read_dir(dir).expect("screens") {
            let file = file.expect("file").path();
            if file.extension().is_none_or(|e| e != "txt") {
                continue;
            }
            let fixture = std::fs::read_to_string(&file).expect("capture");
            let shown = screen(&fixture);
            assert_eq!(
                match_waiting_reason(&patterns, shown),
                match_waiting_reason(&full, shown),
                "{file:?}"
            );
            checked += 1;
        }
    }
    assert!(checked >= 124);
}

#[test]
fn plain_and_ruled_special_drafts_keep_their_reasons() {
    let rules = builtin_patterns("codex");
    for (capture, reason) in [
        (
            include_str!("../tests/fixtures/codex-0.177.3/slash.txt"),
            "입력창에 작성 중인 내용이 있습니다",
        ),
        (
            include_str!("../tests/fixtures/codex-0.177.3/mention.txt"),
            "입력창에 작성 중인 내용이 있습니다",
        ),
        (
            include_str!("../tests/fixtures/codex-0.177.3/editor.txt"),
            "확인 화면이 열려 있습니다",
        ),
        (
            include_str!("../tests/fixtures/codex-0.177.3/editor-narrow.txt"),
            "확인 화면이 열려 있습니다",
        ),
    ] {
        let shown = screen(capture);
        for pane in [shown, &plain(shown)] {
            assert_eq!(match_waiting_reason(&rules, pane), Some(Some(reason)));
        }
    }
}

#[test]
fn a_ready_field_alone_identifies_a_plain_command_or_mention() {
    let rules = builtin_patterns("codex");
    for command in ["/re", "@file"] {
        for status in [
            "  model · Ready",
            "  Ready · model",
            "  Ready",
            "  model · Ready · high",
        ] {
            assert_eq!(
                match_waiting_reason(&rules, &format!("› {command}\n{status}")),
                Some(Some("입력창에 작성 중인 내용이 있습니다"))
            );
        }
        assert!(!matches_waiting(
            &rules,
            &format!("› {command}\n  Not Ready")
        ));
    }
}

#[test]
fn only_approval_and_question_rules_skip_the_ordinary_draft_rows() {
    let mut rules = builtin_patterns("codex");
    for text in [
        "Yes, proceed with the tests",
        "how to submit",
        "first\n  Yes, proceed",
        "first\n  enter submit",
    ] {
        for input in [format!("› {text}"), format!("{RULE}\n› {text}\n{RULE}")] {
            let pane = format!("{input}\n  ? for shortcuts");
            assert_eq!(match_waiting_reason(&rules, &pane), None);
            for (hint, reason) in [
                ("  Yes, proceed", "명령·권한 승인을 기다립니다"),
                ("  enter submit", "질문 응답을 기다립니다"),
            ] {
                assert_eq!(
                    match_waiting_reason(&rules, &format!("{pane}\n{hint}")),
                    Some(Some(reason))
                );
            }
        }
    }
    for (text, reason) in [
        ("Input disabled.", "선택을 기다립니다"),
        (
            "Viewing sub-agent — direct input is disabled",
            "다른 스레드를 보고 있습니다",
        ),
        ("draft  Shell mode", "터미널이 셸 모드 입력 상태입니다"),
        (
            "draft  Side from main thread",
            "다른 스레드를 보고 있습니다",
        ),
        ("draft  enter select · esc back", "선택을 기다립니다"),
    ] {
        for input in [format!("› {text}"), format!("{RULE}\n› {text}\n{RULE}")] {
            assert_eq!(
                match_waiting_reason(&rules, &format!("{input}\n  ? for shortcuts")),
                Some(Some(reason))
            );
        }
    }
    rules.tail.push(WaitingRule {
        regex: regex::Regex::new("Yes, proceed").expect("pattern"),
        reason: None,
    });
    assert_eq!(
        match_waiting_reason(&rules, "› Yes, proceed\n  ? for shortcuts"),
        Some(None)
    );
}
