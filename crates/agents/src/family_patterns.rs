//! Waiting patterns that come with a tool family, the `hooks` of a profile. They mark the
//! prompts that stop the tool until the user decides, so every profile of the family gets them,
//! whatever its id, and a profile's own `waitingPatterns` add to them (see `profile::compiled`).
//!
//! Codex 승인·결정 화면, 확인 상자, 입력 상자·목록·설정의 힌트 줄, 입력창의 셸 모드·하위 에이전트·/side
//! 표시와 화면을 덮는 보기는 0.164.0~0.166.0 공개 소스가 그리는 화면(소스 기반, 실제 화면 아님),
//! 폴더 신뢰 화면은 0.164.0 실제 녹화와 0.166.0 소스, hook 검토 화면은 0.164.0 실행 파일 문자열(실제 화면
//! 아님)이다. Claude 폴더 신뢰 대화와 셸 모드 footer는 설치본 2.1.308의 코드에서, opencode 셸 모드 힌트는
//! 설치본 1.19.3의 코드에서 읽은 문자열 기반이다. Antigravity 화면은 모두 agy 1.5.17 실제 녹화다. 다른 UI
//! 유형·버전은 실제 fixture로 보강한다.
use crate::profile::Hooks;

/// One built-in waiting pattern and the concise Korean reason shown when it matches.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StaticPattern {
    pub pattern: &'static str,
    pub reason: &'static str,
}

/// One dynamically built screen-level waiting pattern and its Korean reason.
#[derive(Debug, Clone)]
pub(crate) struct DynamicPattern {
    pub pattern: String,
    pub reason: &'static str,
}

/// The waiting patterns of one family, before they are compiled.
#[derive(Debug, Default)]
pub(crate) struct FamilyPatterns {
    /// Read over the last 6 non-empty rows (see `watch::matches_waiting`).
    pub tail: &'static [StaticPattern],
    /// Read over the whole capture.
    pub screen: Vec<DynamicPattern>,
}

pub(crate) fn family_patterns(hooks: Hooks) -> FamilyPatterns {
    match hooks {
        Hooks::Claude => FamilyPatterns {
            tail: CLAUDE,
            screen: Vec::new(),
        },
        Hooks::Codex => FamilyPatterns {
            tail: CODEX,
            screen: CODEX_DIALOGS
                .iter()
                .map(|(title, choices, reason)| DynamicPattern {
                    pattern: dialog(title, choices),
                    reason,
                })
                .chain(CODEX_SCREENS.iter().map(|entry| DynamicPattern {
                    pattern: entry.pattern.to_owned(),
                    reason: entry.reason,
                }))
                .collect(),
        },
        Hooks::Pi => FamilyPatterns {
            tail: PI,
            screen: Vec::new(),
        },
        Hooks::Opencode => FamilyPatterns {
            tail: OPENCODE,
            screen: Vec::new(),
        },
        Hooks::Antigravity => FamilyPatterns {
            tail: ANTIGRAVITY,
            screen: Vec::new(),
        },
        Hooks::Omp | Hooks::None | Hooks::Synthetic => FamilyPatterns::default(),
    }
}

pub(crate) const REASON_TRUST: &str = "폴더 신뢰를 확인하고 있습니다";
pub(crate) const REASON_SHELL: &str = "터미널이 셸 모드 입력 상태입니다";
pub(crate) const REASON_APPROVAL: &str = "명령·권한 승인을 기다립니다";
pub(crate) const REASON_QUESTION: &str = "질문 응답을 기다립니다";
pub(crate) const REASON_CHOICE: &str = "선택을 기다립니다";
const REASON_HOOKS: &str = "훅 실행 검토를 기다립니다";
const REASON_OVERLAY: &str = "확인 화면이 열려 있습니다";
const REASON_THREAD: &str = "다른 스레드를 보고 있습니다";
const REASON_DRAFT: &str = "입력창에 작성 중인 내용이 있습니다";
const REASON_QUEUED: &str = "대기 중인 지시가 있습니다";

/// Claude Code. Its hooks report its waits, but none reports its folder-trust dialog, which
/// comes before any of them, or a draft the user left in shell mode, where Enter would run the
/// draft and a send pasted after it as a shell command.
const CLAUDE: &[StaticPattern] = &[
    // Folder trust. Evidence: crates/agents/tests/fixtures/claude-2.1.308/trust.txt (문자열 기반:
    // the dialog's code in the installed 2.1.308, not a real capture). The declining choice comes
    // first and holds the cursor, the choices have no number, and the accessible layout prints
    // them as "y. …" and "n. …".
    StaticPattern {
        pattern: r"(?m)^\s*(?:[❯›>]\s*)?(?:(?:\d+|[yn])[.)]\s+)?(?:Yes, I trust this folder|No, continue without these permissions)",
        reason: REASON_TRUST,
    },
    // Shell mode: Claude Code 2.1.308's bash-mode footer, also drawn in the `?` help.
    StaticPattern {
        pattern: r"(?m)! for shell mode",
        reason: REASON_SHELL,
    },
];

/// Codex. Its `notify` reports only finished turns, so every prompt is matched on screen.
/// More specific prompts come before generic confirmation/footer rules so the displayed reason
/// names what Codex is waiting for.
const CODEX: &[StaticPattern] = &[
    // Folder trust. Evidence: crates/agents/tests/fixtures/codex-0.164.0/trust.txt (real
    // capture), and for a folder saved as untrusted or a task started while it was trusted,
    // codex-0.166.0/trust-restricted.txt and trust-existing-task.txt (소스 기반:
    // onboarding/trust_directory.rs of rust-v0.164.0 to rust-v0.166.0). Codex wraps the
    // explanation to the terminal width, which can push it out of the matched tail, so this
    // anchors on the first choice row, always among the last rows.
    StaticPattern {
        pattern: r"(?im)^\s*(?:[›>]\s*)?(?:\d+[.)]\s+)?(?:Trust and continue|Open restricted|Open existing task)\s*$",
        reason: REASON_TRUST,
    },
    // Hooks review. Evidence: crates/agents/tests/fixtures/codex-0.164.0/hooks-review.txt
    // (문자열 기반: sentences from the 0.164.0 binary, not a real capture). Either choice row marks
    // the prompt; "N hooks need review before they can run." is only a notice.
    StaticPattern {
        pattern: r"(?im)^\s*(?:[›>]\s*)?(?:\d+[.)]\s+)?(?:Trust all and continue|Continue without trusting \(hooks won['’]t run\))",
        reason: REASON_HOOKS,
    },
    // A command or mention draft can capture the pasted text even when the list has
    // no Enter hint. The composer has a lower rule or a status footer.
    // See codex-0.177.3/{slash,mention,editor,editor-narrow}.txt.
    StaticPattern {
        pattern: r"(?m)^›[ \t]+[/@][^\n]*\n─{8,}[ \t]*$|^›[ \t]+[/@][^\n]*\n(?:  [^\n]*\n)*  (?:[^\n]*(?:\? for shortcuts| · ~?/|% context left)[^\n]*|[ \t]*(?:[^\n]* · )?Ready(?: · [^\n]*)?[ \t]*)\z",
        reason: REASON_DRAFT,
    },
    // Ctrl+G can leave the regular prompt on screen while the editor owns input.
    // Its footer is clipped to the available width, down to 'Save and close e' at 18.
    StaticPattern {
        pattern: r"(?m)^[ \t]*Save and close external editor\b|^(?:─{8,}|›(?: [^\n]*)?)\n(?:  [^\n]*\n)?[ \t]+Save and close e",
        reason: REASON_OVERLAY,
    },
    StaticPattern {
        pattern: r"(?m)^[ \t]*(?:› )?Input disabled\.[ \t]*$|^[ \t]*(?:> )?1\. Sign in with ChatGPT[ \t]*$",
        reason: REASON_CHOICE,
    },
    // Clipped footers can hide "Shell mode"; the composer itself still has a leading bang.
    StaticPattern {
        pattern: r"(?m)^!(?:[ \t][^\n]*)?\n─{8,}[ \t]*(?:\n[^\n]* · [^\n]*)?\z",
        reason: REASON_SHELL,
    },
    // 11. States of the prompt box itself, where Enter would not hand a send to the task's agent
    //     as a prompt (lines of rust-v0.166.0).
    StaticPattern {
        pattern: r"(?m)[ \t]{2}Shell mode[ \t]*$",
        reason: REASON_SHELL,
    },
    StaticPattern {
        pattern: r"(?m)Viewing sub-agent — direct input is disabled",
        reason: REASON_THREAD,
    },
    StaticPattern {
        pattern: r"(?m)(?:^[ \t]*|[ \t]{2})Side from (?:main thread|parent thread \()",
        reason: REASON_THREAD,
    },
    // 2. Approval choices: commands, network hosts, permissions, edits, terminal input, MCP, verification.
    StaticPattern {
        pattern: r"(?m)^\s*(?:[›>]\s*)?(?:\d+[.)]\s+)?(?:Yes, proceed|Yes, just this once|Yes, and (?:don't ask again|allow this host|allow these permissions)|Yes, grant (?:these permissions|for this turn)|Yes, provide the requested info|Verify and approve|No, and tell Codex|No, and block this host|No, continue without (?:running it|permissions)|No, but continue without it|Cancel this request)",
        reason: REASON_APPROVAL,
    },
    // 3. MCP forms and the model's questions: tool-call choices, and the footers.
    StaticPattern {
        pattern: r"(?m)^\s*(?:[›>]\s*)?(?:\d+[.)]\s+)?(?:Allow|Allow for this session|Always allow|Deny|Cancel)\s+(?:Run the tool and|Allow this request and|Decline this request and continue|Cancel this (?:tool call|request))",
        reason: REASON_APPROVAL,
    },
    StaticPattern {
        pattern: r"(?m)\bto submit(?: all| answer)?(?: \||[ \t]*$)",
        reason: REASON_QUESTION,
    },
    // 4. An MCP URL request: "tab / ↑ ↓ move · enter select · esc close".
    StaticPattern {
        pattern: r"(?m)\bmove · \S+ select\b",
        reason: REASON_CHOICE,
    },
    // 5. Choices at start: an update, a new model, the folder to resume in, an archived conversation.
    StaticPattern {
        pattern: r"(?m)^\s*(?:[›>]\s*)?(?:\d+[.)]\s+)?(?:Update now \(runs |Skip until next version|Try new model|Use existing model|(?:Use|Always use) (?:session|current) directory|Unarchive and |Run without daemon this time|Restart with these settings)",
        reason: REASON_CHOICE,
    },
    // 6. Lists Codex opens on its own when a turn ends or stalls.
    StaticPattern {
        pattern: r"(?m)^\s*(?:[›>]\s*)?(?:\d+[.)]\s+)?(?:Yes, implement this plan|Yes, clear context and implement|No, stay in Plan mode|Keep current model|Enable Daybreak|Acknowledge findings|Resume another chat|Retry with a faster model|Dismiss and keep waiting|Stop and retry)",
        reason: REASON_CHOICE,
    },
    // 1. Generic confirmation/submit/save/continue footer.
    StaticPattern {
        pattern: r"(?m)^\s*Press [^A-Z\s\[]\S* to (?:confirm|submit|save|continue)\b",
        reason: REASON_APPROVAL,
    },
    // 7. The footer of any other list ("enter select · esc back").
    StaticPattern {
        pattern: r"(?m)^\s*\S+ (?:select|choose|confirm|open) · \S+ back\s*$",
        reason: REASON_CHOICE,
    },
    // 8. Any other hint row that offers Enter next to another hint after " · ".
    StaticPattern {
        pattern: r"(?m)(?:^[ \t]*|[ \t]{2}|[ \t]·[ \t])(?:[a-z]+/)*enter(?:/[a-z]+)*[ \t][^·\n]*?[ \t]·(?:[ \t]|$)|[ \t]·[ \t](?:[a-z]+/)*enter(?:/[a-z]+)*[ \t][^\s·][^·\n]*$",
        reason: REASON_CHOICE,
    },
    // 9. Rows that space their hints by two blanks (model's questions, resume picker, command center).
    StaticPattern {
        pattern: r"(?m)(?:^[ \t]*|[ \t]{2})enter[ \t](?:to[ \t])?(?:submit|resume|fork|open|rename)(?:[ \t]{2}|[ \t]*$)",
        reason: REASON_QUESTION,
    },
    // 10. Views whose hint rows leave Enter out.
    StaticPattern {
        pattern: r"(?m)^[ \t]*esc (?:back|close|clear search)[ \t]*$",
        reason: REASON_OVERLAY,
    },
    StaticPattern {
        pattern: r"(?m)^[ \t]*(?:t trust|Managed \(always on\)) · esc back[ \t]*$",
        reason: REASON_HOOKS,
    },
    StaticPattern {
        pattern: r"(?m)^[ \t]*(?:Press the |First key: )[^\n]*\. Esc cancels\.[ \t]*$",
        reason: REASON_OVERLAY,
    },
    StaticPattern {
        pattern: r"(?m)^\s*Use \S+ to move, [^A-Z\s\[]\S* to (?:select|toggle)\b",
        reason: REASON_CHOICE,
    },
    StaticPattern {
        pattern: r"(?m)(?:^|[ \t])k keep & next\b|\bdismiss & close\b",
        reason: REASON_OVERLAY,
    },
    StaticPattern {
        pattern: r"(?m)\btab(?:/\S+)? report · z \S",
        reason: REASON_OVERLAY,
    },
];

/// pi. Its extension reports the folder trust question and extension dialogs. The trust
/// question is matched on screen as well: a send taken without the extension's ready report,
/// 30 s after the launch, must not answer it.
const PI: &[StaticPattern] = &[
    // Folder trust. Evidence: crates/agents/tests/fixtures/pi-1.3.0/trust.txt (real capture).
    StaticPattern {
        pattern: r"(?im)^\s*(?:→\s*)?Do not trust\s*\n\s*(?:→\s*)?Do not trust \(this session only\)\s*$",
        reason: REASON_TRUST,
    },
];

/// opencode. Its plugin reports its permission prompts and questions, but not a draft the user
/// left in shell mode, where Enter would run the draft and a send pasted after it as a shell
/// command.
const OPENCODE: &[StaticPattern] = &[
    // Shell mode. Evidence: crates/agents/tests/fixtures/opencode-1.19.3/shell-mode.txt.
    StaticPattern {
        pattern: r"\besc exit shell mode\b",
        reason: REASON_SHELL,
    },
];

/// Antigravity (`agy`). Its hooks report a turn's start and end only, so every prompt is matched on
/// screen.
const ANTIGRAVITY: &[StaticPattern] = &[
    // Folder trust (trust.txt, trust-default-statusline.txt).
    StaticPattern {
        pattern: r"(?m)^[> ] (?:Yes, I trust this folder|No, exit)[ \t]*(?:\n[^─\n][^\n]*)*\z",
        reason: REASON_TRUST,
    },
    // Tool approval (approval.txt, approval-six-options.txt).
    StaticPattern {
        pattern: r"(?m)^[> ] [1-9]\. (?:Yes|No), [^\n]*(?:\n[^─\n][^\n]*)*\z",
        reason: REASON_APPROVAL,
    },
    // Any list or menu that takes the arrow keys and Enter.
    StaticPattern {
        pattern: r"(?m)↑/↓ Navigate\b[^\n]*(?:\n[^─\n][^\n]*)*\z",
        reason: REASON_CHOICE,
    },
    // Shell mode (shell-mode.txt, shell-mode-draft.txt).
    StaticPattern {
        pattern: r"(?m)^─{20,}\n!(?:[ \t][^\n]*)?\n(?:  [^\n]*\n)*─{20,}$",
        reason: REASON_SHELL,
    },
    // A draft that starts with `/` (slash-draft.txt).
    StaticPattern {
        pattern: r"(?m)^─{20,}\n> /[^\n]*\n(?:  [^\n]*\n)*─{20,}$",
        reason: REASON_DRAFT,
    },
    // A prompt queued behind the running turn (queued.txt).
    StaticPattern {
        pattern: r"(?m)^▸ [^\n]* \(alt\+m to send immediately\)[ \t]*$",
        reason: REASON_QUEUED,
    },
];

/// The dialogs Codex opens with `SelectionViewParams::confirmation()`, by title, choices and reason.
const CODEX_DIALOGS: [(&str, &str, &str); 15] = [
    (
        r"Resume paused goal\?",
        "Resume goal|Leave paused",
        REASON_CHOICE,
    ),
    (
        r"Replace goal\?",
        "Replace current goal|Cancel",
        REASON_CHOICE,
    ),
    (
        "Chat paused as a precaution",
        "Acknowledge findings and continue|Back",
        REASON_CHOICE,
    ),
    (
        r"Stop this attempt and retry\?",
        "Keep waiting|Stop and retry",
        REASON_CHOICE,
    ),
    (
        r"Enable (?:subagents|memories)\?",
        "Yes, enable|Not now",
        REASON_CHOICE,
    ),
    (
        r"Use this reset\?",
        "Yes, use reset|No, go back",
        REASON_CHOICE,
    ),
    (
        r"Enable full access\?",
        "Yes, continue anyway|Cancel",
        REASON_APPROVAL,
    ),
    (
        r"Delete this worktree\?",
        "Cancel|Delete worktree",
        REASON_APPROVAL,
    ),
    (
        r"Archive this session\?",
        "No, don't archive|Yes, archive",
        REASON_CHOICE,
    ),
    (
        r"Delete this session\?",
        "No, keep this session|Yes, delete and (?:exit|return to command center)",
        REASON_APPROVAL,
    ),
    (
        r"Remove [^\n]*",
        "Remove marketplace|Back to plugins",
        REASON_APPROVAL,
    ),
    (r"Upload logs\?", "Yes|No", REASON_APPROVAL),
    (
        r"Restart background server\?",
        "Cancel|Restart",
        REASON_CHOICE,
    ),
    (
        r"Update daemon and exit Codex\?",
        "Cancel|Update and exit",
        REASON_CHOICE,
    ),
    (
        r"(?:Archive|Permanently delete) “[^\n]*",
        "Cancel|(?:Archive|Permanently delete) task and child agents",
        REASON_APPROVAL,
    ),
];

/// Views that cover the screen and read no prompt, by rows they always draw.
const CODEX_SCREENS: &[StaticPattern] = &[
    StaticPattern {
        pattern: r"(?m)^/ (?:T R A N S C R I P T|D I F F|P A T C H|E X E C|P E R M I S S I O N S|E L I C I T A T I O N|U S E R  V E R I F I C A T I O N|What we detected)[ /]*$",
        reason: REASON_OVERLAY,
    },
    StaticPattern {
        pattern: r"(?m)^[ \t]*Keypress Inspector[ \t]*\n[ \t]*Press any key to see what Codex receives\b",
        reason: REASON_OVERLAY,
    },
];

/// A dialog drawn anywhere on the screen: its title alone on its row (the dialog's margin before
/// it, its blank width or the end of the row after it), then within 40 rows one of its numbered
/// choices, after the cursor or the dialog's margin and before its description column or the end
/// of the row. The words in a sentence are spaced singly and do not match.
fn dialog(title: &str, choices: &str) -> String {
    format!(
        r"(?m)[ \t]{{2}}(?:{title})(?:[ \t]{{2}}[^\n]*|[ \t]*)\n(?:[^\n]*\n){{0,40}}?[^\n]*?(?:›|[ \t])[ \t]\d+\.[ \t](?:{choices})(?:[ \t]{{2}}|[ \t]*$)"
    )
}
