use super::*;

fn windows() -> Vec<String> {
    vec!["main".into(), CAPTURE.into()]
}

#[test]
fn a_late_capture_preload_cannot_create_a_window_or_revoke_an_active_quit() {
    let mut quit = Quit::default();
    let main = quit.register("main");
    let labels = vec!["main".to_owned()];
    for install in [false, true] {
        let round = if install {
            quit.start(labels.clone())
        } else {
            quit.start_confirmed(labels.clone(), CaptureDraft::default())
        }
        .unwrap();
        let epoch = quit.epoch();
        assert!(!quit.reserve_capture());
        assert_eq!(quit.epoch(), epoch);
        quit.ack("main", main, round, true);
        assert!(quit.seal(round, &labels));
        assert!(!quit.reserve_capture());
        quit.unseal(round);
        assert!(quit.reserve_capture());
        assert!(quit.start(labels.clone()).is_none());
        quit.complete_window();
    }
}

fn capture(has_draft: bool) -> (Quit, u64, CaptureDraft) {
    let mut quit = Quit::default();
    let main = quit.register("main");
    let draft = CaptureDraft {
        lease: quit.register(CAPTURE),
        revision: 1,
        has_draft,
    };
    assert!(quit.report_capture(draft));
    (quit, main, draft)
}

#[test]
fn capture_reports_never_regress_across_out_of_order_delivery_and_reloads() {
    let (mut quit, _, first) = capture(false);
    let before = quit.epoch();
    assert!(quit.report_capture(first));
    assert_eq!(quit.epoch(), before);
    let newest = CaptureDraft {
        revision: 101,
        has_draft: true,
        ..first
    };
    assert!(quit.report_capture(newest));
    assert!(
        quit.epoch() > before,
        "an edit revokes the installation ticket"
    );
    for revision in (1..=101).rev() {
        assert!(!quit.report_capture(CaptureDraft { revision, ..first }));
    }
    assert_eq!(quit.capture_draft(true), Some(newest));
    assert_eq!(quit.capture_draft(false), None);
    assert!(quit.start(windows()).is_none());
    let next = CaptureDraft {
        lease: quit.register(CAPTURE),
        ..first
    };
    quit.unregister(CAPTURE, first.lease);
    assert_eq!(quit.capture_draft(true), None);
    assert!(!quit.report_capture(newest));
    assert!(quit.report_capture(next));
    assert_eq!(quit.capture_draft(true), Some(next));
    assert!(quit.start_confirmed(windows(), first).is_none());
}

#[test]
fn only_exact_approved_generation_can_be_discarded_after_freezing() {
    let (mut quit, main, draft) = capture(true);
    assert!(quit.can_show_capture());
    assert!(quit.start(windows()).is_none(), "an update cannot discard");
    assert!(
        quit.start_confirmed(
            windows(),
            CaptureDraft {
                has_draft: false,
                ..draft
            }
        )
        .is_none()
    );
    let round = quit.start_confirmed(windows(), draft).unwrap();
    assert!(!quit.can_show_capture());
    quit.ack("main", main, round, true);
    quit.ack(CAPTURE, draft.lease, round, true);
    assert!(!quit.ack_capture(
        round,
        CaptureDraft {
            lease: main,
            ..draft
        },
        true
    ));
    assert!(!quit.capture_ready(round));
    assert!(!quit.seal(round, &windows()));
    assert!(quit.ack_capture(round, draft, true));
    assert!(quit.capture_ready(round));
    assert!(quit.seal(round, &windows()));
    assert!(!quit.can_show_capture());
    assert!(!quit.report_capture(CaptureDraft {
        revision: 2,
        ..draft
    }));
}

#[test]
fn unsent_capture_edits_and_unsafe_renderers_block_both_exit_paths() {
    for has_draft in [false, true] {
        let (mut quit, main, draft) = capture(has_draft);
        let updated = CaptureDraft {
            revision: 2,
            has_draft: true,
            ..draft
        };
        let first = quit.start_confirmed(windows(), draft).unwrap();
        quit.ack("main", main, first, true);
        assert!(!quit.ack_capture(first, updated, true));
        assert!(!quit.ack_capture(first, draft, true));
        assert!(!quit.seal(first, &windows()));
        quit.unseal(first);
        assert!(quit.can_show_capture());
        let second = quit.start_confirmed(windows(), draft).unwrap();
        assert!(!quit.ack_capture(first, draft, true));
        assert_eq!(quit.status(second, &windows()), Status::Waiting);
        assert!(!quit.ack_capture(second, draft, false));
        assert_eq!(quit.status(second, &windows()), Status::Failed);
        quit.unseal(second);
        let third = quit.start_confirmed(windows(), draft).unwrap();
        assert!(quit.ack_capture(third, draft, true));
        assert!(quit.report_capture(updated));
        quit.ack("main", main, third, true);
        assert!(!quit.seal(third, &windows()));
        quit.unseal(third);
        assert!(quit.start_confirmed(windows(), draft).is_none());
        assert!(quit.start(windows()).is_none());
    }
}

#[test]
fn capture_can_revoke_its_ack_before_seal_even_if_the_edit_report_is_missing() {
    let (mut quit, main, draft) = capture(false);
    let round = quit.start(windows()).unwrap();
    assert!(quit.ack_capture(round, draft, true));
    quit.ack("main", main, round, true);
    let revised = CaptureDraft {
        revision: 2,
        ..draft
    };
    assert!(!quit.ack_capture(round, revised, false));
    assert!(!quit.ack_capture(round, draft, true));
    assert!(!quit.seal(round, &windows()));
}

#[test]
fn quarantined_installer_rejects_frozen_capture_acks_without_reopening_admission() {
    let (mut quit, main, draft) = capture(false);
    let round = quit.start(windows()).unwrap();
    assert!(quit.ack_capture(round, draft, true));
    quit.ack("main", main, round, true);
    quit.hold();
    assert!(!quit.ack_capture(round, draft, true));
    assert!(!quit.seal(round, &windows()));
    assert!(!quit.can_show_capture());
    assert!(!quit.reserve_window());
    quit.unseal(round);
    assert!(quit.can_show_capture());
}

#[test]
fn missing_window_is_not_an_unreported_live_window_and_destroy_revokes_a_round() {
    let (mut quit, main, draft) = capture(false);
    let round = quit.start(windows()).unwrap();
    assert!(quit.ack_capture(round, draft, true));
    quit.ack("main", main, round, true);
    quit.invalidate(CAPTURE);
    assert_eq!(quit.capture_draft(true), None);
    assert_eq!(quit.capture_draft(false), Some(CaptureDraft::default()));
    let labels = vec!["main".into()];
    assert!(!quit.seal(round, &labels));
    quit.unseal(round);
    let retry = quit.start(labels.clone()).unwrap();
    assert!(quit.capture_ready(retry));
    quit.ack("main", main, retry, true);
    assert!(quit.seal(retry, &labels));
}
