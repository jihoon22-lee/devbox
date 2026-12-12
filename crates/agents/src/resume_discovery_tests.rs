//! A Codex resume with no verified thread cannot assume a shared checkout identifies it.
use super::*;

/// An unbound inline task might share its checkout with another Codex. Even one primary
/// rollout with a recent turn proves nothing about which launch wrote it.
#[test]
fn an_unbound_inline_resume_does_not_adopt_another_session_in_the_same_folder() {
    with_fake_tmux(
        "resume_discovery_tests::an_unbound_inline_resume_does_not_adopt_another_session_in_the_same_folder",
        || async {
            let f = codex_fixture().await;
            f.rollout(
                "other",
                "user",
                "2026-10-13T00:00:01Z",
                "one",
                "2026-10-13T00:00:02Z",
            );
            end_first_launch(&f).await;
            let unbound = f.svc.launch_binding("a").await.expect("binding");
            let result = f.svc.resume("a").await;
            assert!(matches!(
                result,
                Err(Fail::Domain(AgentsError::SessionMetadata { .. }))
            ));
            assert_eq!(
                f.svc.launch_binding("a").await.expect("owned fixture"),
                unbound
            );
            assert!(resume_files(&f).is_empty());
        },
    );
}

/// With no thread verified before, a session without a turn since the launch is not known to
/// be the task's, and neither is no session: the launch may have ended at Codex's login or
/// trust screen. Resume fails and starts nothing.
#[test]
fn codex_resume_without_a_verifiable_session_fails_without_starting_codex() {
    with_fake_tmux(
        "resume_discovery_tests::codex_resume_without_a_verifiable_session_fails_without_starting_codex",
        || async {
            for case in ["a rollout without a turn", "no rollout"] {
                let f = codex_fixture().await;
                if case == "a rollout without a turn" {
                    let path = f.rollout(
                        "primary",
                        "user",
                        "2026-10-13T00:00:01Z",
                        "one",
                        "2026-10-13T00:00:02Z",
                    );
                    let text = fs::read_to_string(&path).expect("rollout");
                    let (meta, _) = text.split_once('\n').expect("session_meta line");
                    fs::write(&path, format!("{meta}\n")).expect("only session_meta");
                }
                end_first_launch(&f).await;
                let before = f.svc.get("a").await.expect("task");
                let binding = f.svc.launch_binding("a").await.expect("binding");
                assert!(binding.thread_id.is_none(), "{case}");
                let error = f.svc.resume("a").await.expect_err("no verifiable session");
                assert_eq!(
                    serde_json::to_value(match &error {
                        Fail::Domain(e) => e,
                        _ => panic!("expected domain error: {error:?}"),
                    })
                    .expect("error")["code"],
                    "agents.session_metadata",
                    "{case}"
                );
                assert_eq!(f.svc.get("a").await.expect("task"), before, "{case}");
                assert_eq!(
                    f.svc.launch_binding("a").await.expect("binding"),
                    binding,
                    "{case}"
                );
                assert!(
                    resume_files(&f).is_empty(),
                    "{case}: no start script, so no Codex"
                );
            }
        },
    );
}
