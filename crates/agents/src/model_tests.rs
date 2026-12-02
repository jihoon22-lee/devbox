use super::*;
use devbox_git::GitError as G;
use devbox_protocol::Fail;

#[test]
fn confirmation_requests_require_the_reviewed_fields() {
    let missing_base = r#"{"id":"a","strategy":"merge","expect":{"headOid":"abc"}}"#;
    assert!(serde_json::from_str::<MergeAgent>(missing_base).is_err());
    let missing_count = r#"{"id":"a","expect":{"headOid":"abc"}}"#;
    assert!(serde_json::from_str::<DiscardAgent>(missing_count).is_err());
    let valid = r#"{"id":"a","expect":{"headOid":"abc","unmergedCommits":0}}"#;
    assert!(serde_json::from_str::<DiscardAgent>(valid).is_ok());
    assert!(serde_json::from_str::<MergeAgent>(r#"{"id":"a","strategy":"merge"}"#).is_err());
}

#[test]
fn raw_process_causes_never_become_domain_details() {
    for error in [
        G::Failed {
            op: "add".into(),
            stderr: "PRIVATE_MARKER".into(),
        },
        G::PushFailed {
            stderr: "PRIVATE_MARKER".into(),
        },
        G::GhFailed {
            stderr: "PRIVATE_MARKER".into(),
        },
        G::Internal,
    ] {
        assert!(matches!(git_failure(error), Fail::Internal(_)));
    }
    let partial = G::WorktreeAddPartial {
        branch: "agent/fix".into(),
        path: "/tmp/owned".into(),
        path_exists: true,
        branch_exists: Some(true),
        worktree_registered: None,
        cause: Box::new(G::Failed {
            op: "add".into(),
            stderr: "PRIVATE_MARKER".into(),
        }),
    };
    let Fail::Domain(error) = git_failure(partial) else {
        panic!("remaining resources are actionable")
    };
    let json = serde_json::to_string(&error).expect("serialize domain");
    assert!(!json.contains("PRIVATE_MARKER"));
    assert!(json.contains("/tmp/owned"));
}

#[test]
fn actionable_agent_errors_keep_expected_wire_codes() {
    assert_eq!(
        devbox_protocol::to_wire(&AgentsError::CopyFailed {
            path: Some(".env".into()),
            reason: "exists".into(),
        })
        .code,
        "agents.copy_failed"
    );
    assert_eq!(
        devbox_protocol::to_wire(&AgentsError::PaneCaptureUnavailable).code,
        "agents.pane_capture_unavailable"
    );
    assert_eq!(
        devbox_protocol::to_wire(&AgentsError::ExitCommandBlocked {
            command: ":q".into(),
        })
        .code,
        "agents.exit_command_blocked"
    );
}
