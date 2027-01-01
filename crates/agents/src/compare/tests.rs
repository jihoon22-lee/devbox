use super::*;
use crate::{
    chat::{
        store::put_item,
        test_fixture::{Fixture, item},
    },
    state::AgentState,
};
use devbox_harness::model::{ChatFile, ChatItemBody, ItemStatus};
use serde_json::json;

fn example(id: &str, base: &str, start: u32, len: u32) -> TaskComparison {
    serde_json::from_value(json!({
        "id":id,"archived":false,"repository":"common","worktree":id,"baseOid":base,
        "headOid":"head","expect":"state","dirty":true,"reason":null,
        "files":[{
            "path":"file","inWorkdir":true,"oldPath":null,"status":"modified","staged":false,
            "unstaged":true,"untracked":false,"conflicted":false,"additions":1,
            "deletions":len,"reason":null,
            "ranges":[{"oldStart":start,"oldCount":len,"newStart":1,"newCount":1,
                       "contribution":"unknown","turn":null,"generation":null}]
        }]
    }))
    .expect("comparison fixture")
}

#[test]
fn same_name_does_not_establish_a_common_basis_or_a_git_conflict() {
    let a = example("a", "left", 2, 3);
    let mut b = example("b", "right", 3, 2);
    let pair = overlap(&a, &b);
    assert_eq!(pair.same_repository, Some(true));
    assert_eq!(pair.shared_worktree, Some(false));
    assert_eq!(pair.same_base, Some(false));
    assert_eq!(pair.paths, ["file"]);
    assert!(pair.overlapping_paths.is_empty());
    b.base_oid.clone_from(&a.base_oid);
    let pair = overlap(&a, &b);
    assert_eq!(pair.overlapping_paths, ["file"]);
    assert!(pair.conflicted_paths.is_empty());
    b.repository = Some("unrelated".into());
    assert!(overlap(&a, &b).paths.is_empty());
}

#[test]
fn insertions_only_overlap_at_the_same_gap_and_touching_edits_are_disjoint() {
    let a = example("a", "base", 7, 0);
    let b = example("b", "base", 7, 0);
    let c = example("c", "base", 8, 0);
    assert_eq!(overlap(&a, &b).overlapping_paths, ["file"]);
    assert!(overlap(&a, &c).overlapping_paths.is_empty());
    let a = example("a", "base", 4, 3);
    let b = example("b", "base", 7, 5);
    assert!(overlap(&a, &b).overlapping_paths.is_empty());
}

#[tokio::test]
async fn only_an_exact_unique_completed_report_identifies_a_contribution() {
    use devbox_git::{ChangeStatus, compare::hunks};
    let fixture = Fixture::new();
    fixture.chat("a", AgentState::Idle).await;
    let diff = "@@ -2 +2 @@\n-first\n+edited\n";
    fixture
        .write("a", move |tx, chat, _| {
            for (path, status, open, left_out, turn) in [
                ("ok", ItemStatus::Done, false, 0, "one"),
                ("failed", ItemStatus::Failed, false, 0, "two"),
                ("open", ItemStatus::Done, true, 0, "three"),
                ("cut", ItemStatus::Done, false, 1, "four"),
                ("twice", ItemStatus::Done, false, 0, "five"),
                ("twice", ItemStatus::Done, false, 0, "six"),
            ] {
                let mut row = item(ChatItemBody::Files {
                    status,
                    files: vec![ChatFile {
                        path: path.into(),
                        diff: diff.into(),
                        left_out,
                        ..Default::default()
                    }],
                    more: 0,
                });
                row.turn = Some(turn.into());
                put_item(tx, chat, turn, open, &row)?;
            }
            Ok(())
        })
        .await;
    let reports = evidence::reports(&fixture.svc, "a", "/owned/work").await;
    let edit = &hunks(diff).expect("complete")[0];
    let range = reports.range("ok", None, ChangeStatus::Modified, edit);
    assert_eq!(range.contribution, Contribution::Ai);
    assert_eq!(range.turn.as_deref(), Some("one"));
    assert_eq!(range.generation, Some(1));
    for path in ["failed", "open", "cut", "twice", "absent"] {
        let range = reports.range(path, None, ChangeStatus::Modified, edit);
        assert_eq!(range.contribution, Contribution::Unknown);
        assert!(range.turn.is_none() && range.generation.is_none());
    }
    let other = &hunks("@@ -2 +2 @@\n-first\n+manual\n").expect("other")[0];
    assert_eq!(
        reports
            .range("ok", None, ChangeStatus::Modified, other)
            .contribution,
        Contribution::Unknown
    );
    assert_eq!(
        reports
            .range("ok", None, ChangeStatus::Added, edit)
            .contribution,
        Contribution::Unknown
    );
    let text = serde_json::to_string(&range).expect("wire");
    assert!(!text.contains("first") && !text.contains("edited"));
}

#[tokio::test]
async fn reported_absolute_paths_must_belong_to_the_task_at_both_ends_of_a_move() {
    use devbox_git::{ChangeStatus, compare::hunks};
    use devbox_harness::model::ChatFileChange;
    let fixture = Fixture::new();
    fixture.chat("a", AgentState::Idle).await;
    let diff = "@@ -2 +2 @@\n-first\n+edited\n";
    fixture
        .write("a", move |tx, chat, _| {
            for (at, (path, to)) in [
                ("/owned/work/here", None),
                ("twice", None),
                ("/owned/work/twice", None),
                ("/owned/work-next/sibling", None),
                ("/owned/work/../work/parent", None),
                ("/other/outside", None),
                ("/owned/work/.git/HEAD", None),
                ("/owned/work/source", Some("/owned/work/dest")),
                ("/other/old", Some("/owned/work/to")),
                ("/owned/work/from", Some("/other/new")),
            ]
            .into_iter()
            .enumerate()
            {
                let change = to.map_or(ChatFileChange::Edit, |to| ChatFileChange::Move {
                    to: to.into(),
                });
                let mut row = item(ChatItemBody::Files {
                    status: ItemStatus::Done,
                    files: vec![ChatFile {
                        path: path.into(),
                        change,
                        diff: diff.into(),
                        left_out: 0,
                    }],
                    more: 0,
                });
                row.turn = Some(format!("turn-{at}"));
                put_item(tx, chat, &at.to_string(), false, &row)?;
            }
            Ok(())
        })
        .await;
    let reports = evidence::reports(&fixture.svc, "a", "/owned/work").await;
    let edit = &hunks(diff).expect("whole")[0];
    let edit_of = |path| {
        reports
            .range(path, None, ChangeStatus::Modified, edit)
            .contribution
    };
    assert_eq!(edit_of("here"), Contribution::Ai);
    for path in ["twice", "sibling", "parent", "outside", ".git/HEAD"] {
        assert_eq!(edit_of(path), Contribution::Unknown, "{path}");
    }
    let moved = |from, to| {
        reports
            .range(to, Some(from), ChangeStatus::Renamed, edit)
            .contribution
    };
    assert_eq!(moved("source", "dest"), Contribution::Ai);
    assert_eq!(moved("old", "to"), Contribution::Unknown);
    assert_eq!(moved("from", "new"), Contribution::Unknown);
}

#[tokio::test]
async fn selection_is_bounded_distinct_and_never_derives_ownership_from_a_project_link() {
    use crate::{AgentsError, TaskLocation};
    use devbox_protocol::Fail;
    let f = Fixture::new();
    for ids in [
        vec![],
        vec!["x", "x"],
        vec!["a", "b", "c", "d", "e"],
        vec!["../private"],
    ] {
        let params = CompareTasks {
            ids: ids.into_iter().map(String::from).collect(),
        };
        assert!(matches!(
            f.svc.compare(params).await,
            Err(Fail::Domain(AgentsError::InvalidInput))
        ));
    }
    let mut task = f.chat("a", AgentState::Idle).await;
    task.location = TaskLocation::Directory;
    f.svc
        .db
        .write(move |tx| crate::store::put(tx, &task))
        .await
        .expect("directory");
    let reply = f
        .svc
        .compare(CompareTasks {
            ids: vec!["a".into()],
        })
        .await
        .expect("reply");
    assert!(reply.items[0].reason.is_some());
    assert!(reply.items[0].worktree.is_none());
    assert!(
        f.svc
            .comparison_file("a", "file", &"a".repeat(64))
            .await
            .is_err()
    );
}

fn git_command(root: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").expect("PATH"))
        .env("HOME", root.parent().expect("owned home"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "maintenance.auto=false",
            "-c",
            "gc.auto=0",
        ])
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .expect("fixture Git");
    assert!(out.status.success(), "{args:?}");
    String::from_utf8(out.stdout)
        .expect("Git output")
        .trim_end()
        .to_owned()
}

#[tokio::test]
async fn one_worktree_has_distinct_contributions_and_a_stale_revision_cannot_open_source() {
    use std::fs;
    let f = Fixture::new();
    let owned = tempfile::tempdir().expect("fixture");
    let root = owned.path().join("repo");
    fs::create_dir_all(&root).expect("repo");
    git_command(&root, &["init", "--template=", "-b", "main"]);
    let path = root.join("lib.rs");
    fs::write(&path, "old text\n").expect("before");
    git_command(&root, &["add", "lib.rs"]);
    git_command(&root, &["commit", "-m", "initial"]);
    let base = git_command(&root, &["rev-parse", "HEAD"]);
    fs::write(&path, "new text\n").expect("after");
    let project = root.to_str().expect("owned path").to_owned();
    f.svc
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO projects_projects(id,name,path,added_ms) VALUES('p','P',?1,1)",
                [project],
            )?;
            Ok(())
        })
        .await
        .expect("project");
    for id in ["a", "b", "no-base", "linked"] {
        f.chat(id, AgentState::Idle).await;
        let folder = root.to_str().expect("owned path").to_owned();
        f.write(id, move |tx, chat, task| {
            task.location = TaskLocation::Project;
            task.workdir = folder;
            task.worktree_path = None;
            task.branch = None;
            if matches!(id, "no-base" | "linked") {
                task.base_branch = None;
            }
            if id == "linked" {
                // A project link alone must never yield either physical identity.
                task.location = TaskLocation::Directory;
            }
            if id == "a" {
                let mut report = item(ChatItemBody::Files {
                    files: vec![ChatFile {
                        path: format!("{}/lib.rs", task.workdir),
                        diff: "@@ -1 +1 @@\n-old text\n+new text\n".into(),
                        ..Default::default()
                    }],
                    more: 0,
                    status: ItemStatus::Done,
                });
                report.turn = Some("turn-123".into());
                put_item(tx, chat, "edit", false, &report)?;
            }
            Ok(())
        })
        .await;
    }
    let params = CompareTasks {
        ids: vec!["a".into(), "b".into()],
    };
    let reply = f
        .svc
        .compare(CompareTasks {
            ids: vec!["a".into(), "b".into(), "no-base".into(), "linked".into()],
        })
        .await
        .expect("comparison");
    assert!(reply.items[0].files[0].in_workdir);
    let missing = &reply.items[2];
    assert_eq!(missing.reason, Some(CompareReason::MissingBase));
    assert_eq!(missing.worktree, reply.items[0].worktree);
    assert!(missing.base_oid.is_none() && missing.files.is_empty() && missing.expect.is_none());
    assert_eq!(reply.overlaps[1].shared_worktree, Some(true));
    assert!(reply.overlaps[1].same_base.is_none());
    assert!(reply.overlaps[1].overlapping_paths.is_empty());
    let linked = &reply.items[3];
    assert!(linked.worktree.is_none() && linked.repository.is_none());
    assert!(reply.overlaps[2].shared_worktree.is_none());
    assert_eq!(reply.overlaps[0].shared_worktree, Some(true));
    assert_eq!(reply.overlaps[0].overlapping_paths, ["lib.rs"]);
    let a = &reply.items[0];
    assert_eq!(a.files[0].ranges[0].contribution, Contribution::Ai);
    assert_eq!(
        reply.items[1].files[0].ranges[0].contribution,
        Contribution::Unknown
    );
    let wire = serde_json::to_string(&reply).expect("reply");
    for private in ["old text", "new text", root.to_str().expect("path")] {
        assert!(!wire.contains(private));
    }
    let version = a.expect.as_ref().expect("fingerprint");
    let selected = f
        .svc
        .comparison_file("a", "lib.rs", version)
        .await
        .expect("owned");
    assert_eq!(selected.workdir, root);
    assert_eq!(selected.before.as_deref(), Some("old text\n"));
    assert_eq!(selected.current.as_deref(), Some("new text\n"));
    assert!(f.svc.comparison_file("b", "lib.rs", version).await.is_err());
    fs::write(&path, vec![b'x'; git::MAX_SOURCE + 1]).expect("large source");
    let large = f
        .svc
        .compare(CompareTasks {
            ids: vec!["a".into()],
        })
        .await
        .expect("large file");
    let large_version = large.items[0].expect.as_deref().expect("large version");
    assert!(matches!(
        f.svc.comparison_file("a", "lib.rs", large_version).await,
        Err(devbox_protocol::Fail::Domain(
            AgentsError::InputTooLarge { .. }
        ))
    ));
    fs::write(&path, "alt text\n").expect("same size");
    assert!(f.svc.comparison_file("a", "lib.rs", version).await.is_err());
    let next = f.svc.compare(params.clone()).await.expect("new version");
    assert_eq!(
        next.items[0].files[0].ranges[0].contribution,
        Contribution::Unknown
    );

    git_command(&root, &["commit", "-am", "final"]);
    let head = git_command(&root, &["rev-parse", "HEAD"]);
    let mut task = f.svc.get("a").await.expect("task");
    let review = f
        .svc
        .capture_review(&task, &root, &head, &base)
        .await
        .expect("capture");
    task.state = AgentState::Closed;
    f.svc
        .db
        .write(move |tx| {
            crate::store::put_closed_review(tx, "a", &review)?;
            crate::store::put(tx, &task)
        })
        .await
        .expect("archive");
    fs::write(root.join("another"), "unrelated").expect("unrelated");
    let archived = f.svc.compare(params.clone()).await.expect("archive");
    let saved = &archived.items[0];
    assert!(saved.archived && saved.reason.is_none());
    assert!(saved.worktree.is_none());
    assert_eq!(saved.files.len(), 1);
    assert_eq!(saved.base_oid.as_deref(), Some(base.as_str()));
    assert_eq!(saved.head_oid.as_deref(), Some(head.as_str()));
    assert!(
        f.svc
            .comparison_file("a", "lib.rs", saved.expect.as_deref().expect("version"))
            .await
            .is_err()
    );
    fs::rename(&root, owned.path().join("removed")).expect("move owned repo");
    let offline = f.svc.compare(params).await.expect("offline");
    let saved = &offline.items[0];
    assert!(saved.archived && saved.reason.is_some() && saved.base_oid.is_none());
    assert_eq!(saved.files[0].path, "lib.rs");
    assert!(saved.files[0].ranges.is_empty());
}
