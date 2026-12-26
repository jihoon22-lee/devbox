//! A profile's waiting patterns come with its tool family, whatever its id.
use super::*;

#[test]
fn every_profile_of_a_tool_family_keeps_its_patterns_and_adds_its_own() {
    let profile = |id: &str, hooks, patterns: &[&str]| profile::ToolProfile {
        id: id.into(),
        label: id.into(),
        command: id.into(),
        hooks,
        waiting_patterns: patterns.iter().map(|&p| p.to_owned()).collect(),
        prompt_arg: None,
        acp: None,
    };
    let compiled = profile::compiled(&crate::AgentProfiles {
        items: vec![
            // A configured `codex` replaces the builtin one; the others are added.
            profile("codex", profile::Hooks::Codex, &[]),
            profile("codex-fast", profile::Hooks::Codex, &["(?m)^ready$"]),
            profile("claude-work", profile::Hooks::Claude, &[]),
            profile("pi-alt", profile::Hooks::Pi, &[]),
            profile("opencode-alt", profile::Hooks::Opencode, &[]),
            profile("mine", profile::Hooks::None, &["(?m)^ready$"]),
        ],
        ..Default::default()
    })
    .expect("owned profiles");
    let network = screen(include_str!(
        "../tests/fixtures/codex-0.166.0/approval-network.txt"
    ));
    let dialog = screen(include_str!(
        "../tests/fixtures/codex-0.166.0/dialog-resume-goal-200x50.txt"
    ));
    let claude = screen(include_str!("../tests/fixtures/claude-2.1.308/trust.txt"));
    let claude_shell = screen(include_str!(
        "../tests/fixtures/claude-2.1.308/shell-mode.txt"
    ));
    let pi = screen(include_str!("../tests/fixtures/pi-1.3.0/trust.txt"));
    let opencode = screen(include_str!(
        "../tests/fixtures/opencode-1.19.3/shell-mode.txt"
    ));
    let waits = |id: &str, shown: &str| matches_waiting(&compiled[id], shown);
    for id in ["codex", "codex-fast"] {
        assert!(waits(id, network), "{id}");
        assert!(waits(id, dialog), "{id}");
        assert!(!waits(id, opencode), "{id}");
        assert!(!waits(id, claude_shell), "{id}");
    }
    assert!(waits("claude-work", claude));
    // Claude's shell mode comes with its family, whatever the profile's id, and with no other.
    assert!(waits("claude-work", claude_shell));
    assert!(!waits("pi-alt", claude_shell));
    assert!(waits("pi-alt", pi));
    assert!(waits("opencode-alt", opencode));
    // A profile's own patterns add to its family's.
    assert!(waits("codex-fast", "ready\n"));
    assert!(!waits("codex", "ready\n"));
    assert!(waits("mine", "ready\n"));
    assert!(!waits("mine", opencode));
    // opencode's plugin reports its prompts, so only its shell mode is read from the screen, and
    // `none` has only its own patterns.
    for id in ["opencode-alt", "mine"] {
        for shown in [network, dialog, claude, pi, claude_shell] {
            assert!(!waits(id, shown), "{id}");
        }
    }
}

#[test]
fn builtin_waiting_patterns_report_specific_korean_reasons_while_custom_patterns_fallback() {
    let codex = codex_patterns();
    let trust = screen(include_str!("../tests/fixtures/codex-0.164.0/trust.txt"));
    assert_eq!(
        match_waiting_reason(&codex, trust),
        Some(Some("폴더 신뢰를 확인하고 있습니다"))
    );
    let hooks = screen(include_str!(
        "../tests/fixtures/codex-0.164.0/hooks-review.txt"
    ));
    assert_eq!(
        match_waiting_reason(&codex, hooks),
        Some(Some("훅 실행 검토를 기다립니다"))
    );
    let approval = "› 1. Yes, proceed (y)\n2. No, and tell Codex (esc)\nPress enter to confirm or esc to cancel\n";
    assert_eq!(
        match_waiting_reason(&codex, approval),
        Some(Some("명령·권한 승인을 기다립니다"))
    );
    let opencode = builtin_patterns("opencode");
    let shell = screen(include_str!(
        "../tests/fixtures/opencode-1.19.3/shell-mode.txt"
    ));
    assert_eq!(
        match_waiting_reason(&opencode, shell),
        Some(Some("터미널이 셸 모드 입력 상태입니다"))
    );
    let custom = profile::compiled(&crate::AgentProfiles {
        items: vec![profile::ToolProfile {
            id: "custom".into(),
            label: "Custom".into(),
            command: "custom".into(),
            hooks: profile::Hooks::None,
            waiting_patterns: vec!["CUSTOM_PROMPT".into()],
            prompt_arg: None,
            acp: None,
        }],
        ..Default::default()
    })
    .expect("custom");
    assert_eq!(
        match_waiting_reason(&custom["custom"], "CUSTOM_PROMPT"),
        Some(None)
    );
    let mut t = task();
    apply_event(
        &mut t,
        &AgentEvent::OutputWaiting {
            reason: Some("명령·권한 승인을 기다립니다".into()),
        },
        10,
    );
    assert_eq!(
        t.attention.as_ref().map(|a| a.message.as_str()),
        Some("명령·권한 승인을 기다립니다")
    );
    let mut fallback = task();
    apply_event(
        &mut fallback,
        &AgentEvent::OutputWaiting { reason: None },
        10,
    );
    assert_eq!(
        fallback.attention.as_ref().map(|a| a.message.as_str()),
        Some("입력을 기다립니다")
    );
}
