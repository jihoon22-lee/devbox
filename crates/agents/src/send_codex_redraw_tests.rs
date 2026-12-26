//! Codex can still display its previous input row for the first capture after typing `!`.
//! Replay that transition, including a narrow pane with the shell footer clipped away.
use super::*;

const READY: &str = include_str!("../tests/fixtures/codex-0.167.0/resume-ready.txt");
const SHELL: &str = include_str!("../tests/fixtures/codex-0.177.3/shell.txt");

#[test]
fn a_codex_redraw_before_followup_cannot_turn_the_instruction_into_shell_input() {
    with_fake_tmux(
        "codex_redraw::a_codex_redraw_before_followup_cannot_turn_the_instruction_into_shell_input",
        || async {
            for redraw in [
                SHELL.split_once("\n---\n").expect("screen").1,
                "› old request\n──────────────────\n! echo fixture\n──────────────────",
                "› an ordinary but changed draft",
                "no composer visible",
            ] {
                let f = idle_pane::idle_showing(READY).await;
                fs::write(idle_pane::fake("redraw"), redraw).expect("newly drawn pane");
                let before = f.task().await;
                let sent = f.try_send().await;
                assert!(
                    matches!(
                        sent,
                        Err(devbox_protocol::Fail::Domain(AgentsError::AwaitingInput))
                    ),
                    "{sent:?}"
                );
                assert_eq!(f.task().await, before);
                assert_eq!(
                    idle_pane::calls(),
                    ["list-sessions", "capture-pane", "capture-pane"]
                );
                f.close().await;
            }
        },
    );
}

#[test]
fn a_codex_send_requires_an_ordinary_prompt_even_when_no_shell_footer_fits() {
    with_fake_tmux(
        "codex_redraw::a_codex_send_requires_an_ordinary_prompt_even_when_no_shell_footer_fits",
        || async {
            for visible in [
                "! echo fixture",
                "› !echo fixture",
                "›   /rename",
                "› @mention",
                "no composer visible",
            ] {
                let f = idle_pane::idle_showing(READY).await;
                fs::write(
                    idle_pane::fake("screen"),
                    format!("› old request\n──────────────────\n{visible}\n──────────────────"),
                )
                .expect("owned pane");
                let sent = f.try_send().await;
                assert!(
                    matches!(
                        sent,
                        Err(devbox_protocol::Fail::Domain(AgentsError::AwaitingInput))
                    ),
                    "{visible}: {sent:?}"
                );
                assert!(f.task().await.follow_ups.is_empty());
                f.close().await;
            }
        },
    );
}

#[test]
fn a_stable_codex_composer_accepts_a_followup() {
    with_fake_tmux(
        "codex_redraw::a_stable_codex_composer_accepts_a_followup",
        || async {
            assert_sent_once(
                "──────────────────\n› existing draft\n──────────────────\n  fixture · /owned",
            )
            .await;
        },
    );
}

#[test]
fn a_bare_prompt_is_empty_only_inside_the_codex_composer() {
    with_fake_tmux(
        "codex_redraw::a_bare_prompt_is_empty_only_inside_the_codex_composer",
        || async {
            let f = idle_pane::idle_showing(READY).await;
            let pane = idle_pane::fake("screen");
            fs::write(&pane, "›").expect("clipped screen");
            assert!(matches!(
                f.try_send().await,
                Err(devbox_protocol::Fail::Domain(AgentsError::AwaitingInput))
            ));
            fs::write(
                &pane,
                "──────────────────\n›   \n──────────────────\n  fixture · /owned",
            )
            .expect("empty prompt");
            assert_eq!(f.send().await.follow_ups.len(), 1);
            f.close().await;
        },
    );
}

#[test]
fn a_codex_launch_change_during_redraw_cannot_authorize_a_paste() {
    with_fake_tmux(
        "codex_redraw::a_codex_launch_change_during_redraw_cannot_authorize_a_paste",
        || async {
            let f = idle_pane::idle_showing(READY).await;
            fs::write(idle_pane::fake("hold-capture"), "").expect("pause initial capture");
            let changed = async {
                tokio::time::timeout(std::time::Duration::from_secs(5), async {
                    while !idle_pane::fake("capturing").exists() {
                        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                    }
                })
                .await
                .expect("capture started");
                let mut binding = f.binding().await;
                binding.launch_id = Some("replaced".into());
                let task = f.task().await;
                fs::write(f.svc.phase_path(&task, "replaced"), "tool\n")
                    .expect("replacement marker");
                f.svc
                    .db
                    .write(move |tx| crate::store::put_binding(tx, "a", &binding))
                    .await
                    .expect("replacement binding");
                fs::remove_file(idle_pane::fake("hold-capture")).expect("finish initial capture");
            };
            let (sent, ()) = tokio::join!(f.try_send(), changed);
            assert!(
                matches!(sent, Err(devbox_protocol::Fail::Domain(AgentsError::BadState { state })) if state=="changed")
            );
            assert!(f.task().await.follow_ups.is_empty());
            f.close().await;
        },
    );
}

async fn assert_sent_once(capture: &str) {
    let f = idle_pane::idle_showing(READY).await;
    fs::write(idle_pane::fake("screen"), capture).expect("stable input");
    assert_eq!(f.send().await.follow_ups.len(), 1);
    assert_eq!(
        idle_pane::calls(),
        [
            "list-sessions",
            "capture-pane",
            "capture-pane",
            "load-buffer",
            "paste-buffer",
            "send-keys"
        ]
    );
    f.close().await;
}

#[test]
fn a_divider_above_the_plain_prompt_allows_both_send_reads() {
    with_fake_tmux(
        "codex_redraw::a_divider_above_the_plain_prompt_allows_both_send_reads",
        || async {
            let ready = READY
                .split_once("\n---\n")
                .expect("screen")
                .1
                .replace("› Ask", "────────────\n• Answer\n› Ask");
            assert_sent_once(&ready).await;
        },
    );
}

#[test]
fn an_approval_choice_in_a_draft_only_blocks_sending_in_the_dialog() {
    with_fake_tmux(
        "codex_redraw::an_approval_choice_in_a_draft_only_blocks_sending_in_the_dialog",
        || async {
            let approval = include_str!("../tests/fixtures/codex-0.166.0/approval-exec.txt");
            for text in [
                "Yes, proceed with the tests",
                "1. Yes, proceed (y)",
                "explain how to submit",
            ] {
                let dialog = approval.replace("1. Yes, proceed (y)", text);
                let f = idle_pane::idle_showing(&dialog).await;
                assert!(matches!(
                    f.try_send().await,
                    Err(devbox_protocol::Fail::Domain(AgentsError::AwaitingInput))
                ));
                assert_eq!(idle_pane::calls(), ["list-sessions", "capture-pane"]);
                f.close().await;
                for draft in [
                    format!("────────────\n› {text}\n────────────\n  fixture · /owned"),
                    format!("› {text}\n  ? for shortcuts"),
                ] {
                    assert_sent_once(&draft).await;
                }
            }
        },
    );
}
