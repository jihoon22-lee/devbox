//! The JSON of the wire types of a conversation's state, settings and questions.

use crate::*;
use devbox_harness::{
    adapter::{IgnoredOption, Support, SupportItem, TurnBy},
    model::{Applies, SettingKey},
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

/// Reads `wire` and writes it back unchanged.
fn same<T: Serialize + DeserializeOwned>(wire: Value) -> T {
    let read: T = serde_json::from_value(wire.clone()).expect("read");
    assert_eq!(serde_json::to_value(&read).expect("write"), wire);
    read
}

#[test]
fn a_request_without_the_new_fields_still_reads() {
    let expect = json!({"headOid":"h","baseOid":"o"});
    let discard = json!({"headOid":"h","unmergedCommits":0});
    let rebase: RebaseAgent = same(json!({"id":"a"}));
    assert!(!rebase.stop_running);
    let merge: MergeAgent =
        serde_json::from_value(json!({"id":"a","strategy":"merge","expect":expect}))
            .expect("merge");
    let pr: PrAgent = serde_json::from_value(json!({"id":"a","expect":expect})).expect("pr");
    let discard: DiscardAgent =
        serde_json::from_value(json!({"id":"a","expect":discard})).expect("discard");
    assert!(!merge.stop_running && !pr.stop_running && !discard.stop_running);
    let reopen: ReopenChat = same(json!({"id":"a","generation":1}));
    assert!(!reopen.stop_running && !reopen.ask_again && reopen.trust.is_none());
    let submit: SubmitInstruction = same(json!({"id":"a","requestId":"r","generation":1,
        "content":{"type":"text","text":"t"},"how":{"type":"send"}}));
    let queue: ChangeQueue = same(json!({"id":"a","generation":1,"change":{"type":"resume"}}));
    let start: StartAgentTask = serde_json::from_value(json!({"requestId":"r",
        "target":{"kind":"managed","projectId":null},"profile":"p","prompt":"x"}))
    .expect("start");
    assert!(submit.trust.is_none() && queue.trust.is_none() && start.trust.is_none());
    assert!(
        serde_json::to_value(&start)
            .expect("write")
            .get("trust")
            .is_none()
    );
}

#[test]
fn the_new_request_fields_read_and_write() {
    let trust = json!({"digest":"d","answer":"without"});
    let reopen: ReopenChat = same(json!({"id":"a","generation":1,
        "stopRunning":true,"confirmed":"s","trust":trust,"askAgain":true}));
    assert!(reopen.stop_running && reopen.ask_again);
    assert_eq!(reopen.confirmed.as_deref(), Some("s"));
    assert_eq!(reopen.trust.map(|t| t.answer), Some(TrustChoice::Without));
    same::<TrustAnswer>(json!({"digest":"d","answer":"use"}));
    let confirmed = json!({"id":"a","stopRunning":true,"confirmed":"s"});
    assert!(same::<RebaseAgent>(confirmed.clone()).stop_running);
    assert!(same::<CloseAgent>(confirmed).confirmed.is_some());
    let oid = "0".repeat(40);
    let expect = json!({"headOid":oid,"baseOid":oid,"unmergedCommits":0,"discardFingerprint":null});
    same::<MergeAgent>(
        json!({"id":"a","strategy":"merge","message":null,"expect":expect,
        "stopRunning":true,"confirmed":"s"}),
    );
    same::<PrAgent>(json!({"id":"a","title":null,"body":null,"expect":expect,
        "stopRunning":true,"confirmed":"s"}));
    same::<DiscardAgent>(json!({"id":"a","expect":expect,"stopRunning":true,"confirmed":"s"}));
    same::<ConfigureChat>(json!({"id":"a","generation":1,"version":2,
        "change":{"type":"set","key":"permission","value":null}}));
    same::<ConfigureChat>(json!({"id":"a","generation":1,"version":2,
        "change":{"type":"cancel","key":"effort"},
        "widen":true,"stopRunning":true,"confirmed":"s","trust":trust}));
    same::<CompactChat>(json!({"id":"a","generation":1}));
    let queue: ChangeQueue = same(json!({"id":"a","generation":1,"change":{"type":"resume"},
        "stopRunning":true,"confirmed":"s","trust":trust}));
    assert!(queue.stop_running && queue.confirmed.is_some());
    let submit: SubmitInstruction = same(json!({"id":"a","requestId":"r","generation":1,
        "content":{"type":"text","text":"t"},"how":{"type":"send"},
        "stopRunning":true,"confirmed":"s","trust":trust}));
    assert!(submit.stop_running && submit.confirmed.is_some());
    assert!(!same::<GetCapabilities>(json!({"profile":"codex"})).fresh);
    assert!(same::<GetCapabilities>(json!({"profile":"codex","fresh":true})).fresh);
}

#[test]
fn a_conversation_reads_and_writes() {
    let wire = json!({
        "id":"a","generation":1,"head":2,"process":"on","tool":"codex",
        "turn":{"id":"t","by":"user","startedMs":3},
        "sending":null,"stopping":4,"interrupting":true,"compacting":null,
        "requests":[5],
        "queue":{"paused":"setting","direct":null,"items":[]},
        "failure":null,"chosen":{},"reported":{},"settingsVersion":6,
        "pending":[{"key":"model","value":null,"state":"confirm","message":null,"atMs":7}],
        "carried":null,
        "permissions":[{"value":"read-only","label":"l","note":"n"}],
        "permissionLockedBy":null,"models":null,
        "delegatedBy":null,"delegates":false,
        "applies":{"model":"withInstruction","effort":"byItself","permission":["reopen"],
            "permissionDefault":"reopen"},
        "features":{"steer":true,"compact":false,"slashText":false,"work":true,"images":true},
        "commands":null,"context":{"used":null,"size":200000},"tokens":null,
        "work":null,"folderSettings":"notAsked"
    });
    let read: ChatConversation = same(wire);
    assert_eq!(read.turn.map(|turn| turn.by), Some(TurnBy::User));
    assert_eq!(read.applies.permission, [Applies::Reopen]);
    assert_eq!(
        read.pending.first().map(|p| (p.key, p.state)),
        Some((SettingKey::Model, PendingState::Confirm))
    );
    for state in ["waiting", "asked", "refused", "confirm"] {
        same::<PendingState>(json!(state));
    }
    for lock in ["command", "folder"] {
        same::<PermissionLock>(json!(lock));
    }
}

#[test]
fn every_support_answer_reads_and_writes() {
    for wire in [
        json!({"state":"unsupported"}),
        json!({"state":"missing","command":"codex"}),
        json!({"state":"old","version":"0.1.0","needs":"0.180.0"}),
        json!({"state":"signIn"}),
        json!({"state":"failed","message":"m"}),
    ] {
        same::<ChatSupport>(wire);
    }
    let ready: ChatSupport = same(json!({"state":"ready","version":null,"worked":null,
        "models":null,"permissions":[],"steps":[],
        "features":{"steer":false,"compact":false,"slashText":false,"work":false,"images":false},
        "support":[["steer","unknown"]],
        "ignored":[{"name":"--sandbox","rights":true}]}));
    let ChatSupport::Ready {
        support, ignored, ..
    } = ready
    else {
        panic!("ready");
    };
    assert_eq!(support, [(SupportItem::Steer, Support::Unknown)]);
    assert_eq!(
        ignored,
        Some(vec![IgnoredOption {
            name: "--sandbox".into(),
            rights: true
        }])
    );
}

#[test]
fn the_new_errors_carry_their_fields() {
    let written = |error: AgentsError| serde_json::to_value(error).expect("write");
    assert_eq!(
        written(AgentsError::WorkRunning {
            state: "s".into(),
            turn: false,
            items: vec!["sleep 300".into()],
            total: 1,
            known: true,
        }),
        json!({"code":"agents.work_running",
            "detail":{"state":"s","turn":false,"items":["sleep 300"],"total":1,"known":true}})
    );
    assert_eq!(
        written(AgentsError::FolderTrust {
            tool: "Codex".into(),
            location: crate::TaskLocation::Directory,
            worktree: true,
            folder: "/f".into(),
            files: Box::new([".codex/config.toml".into()]),
            more: 0,
            digest: "d".into(),
            without: true,
            note: None,
            acp: None,
        }),
        json!({"code":"agents.folder_trust","detail":{"tool":"Codex","location":"directory","worktree":true,"folder":"/f",
            "files":[".codex/config.toml"],"more":0,"digest":"d","without":true,"note":null,"acp":null}})
    );
    assert_eq!(
        written(AgentsError::SettingUnknown {
            key: SettingKey::Permission
        }),
        json!({"code":"agents.setting_unknown","detail":{"key":"permission"}})
    );
    assert_eq!(
        written(AgentsError::SettingsChanged { version: 3 }),
        json!({"code":"agents.settings_changed","detail":{"version":3}})
    );
    assert_eq!(
        written(AgentsError::SettingWidens {}),
        json!({"code":"agents.setting_widens","detail":{}})
    );
    assert_eq!(
        written(AgentsError::CompactUnavailable {}),
        json!({"code":"agents.compact_unavailable","detail":{}})
    );
}
