use super::*;
use crate::{chat::test_fixture::Fixture, state::AgentState};
use rusqlite::params;

async fn fixture() -> Fixture {
    let f = Fixture::new();
    f.svc.db.write(|tx|tx.execute_batch(r#"
      CREATE TABLE runtime_runs(id TEXT PRIMARY KEY, owner TEXT NOT NULL, project_id TEXT, started_ms INTEGER NOT NULL, body TEXT NOT NULL);
      INSERT INTO projects_projects(id,name,path,added_ms) VALUES ('p','프로젝트','/no-such-owned-pin-dir',1);
      INSERT INTO runtime_runs VALUES('r','project:p','p',3,'{"run":{"id":"r","projectId":"p","agentId":"a","defId":"check","state":"running","attemptId":"start","kind":"agentTest"}}');
    "#)).await.expect("local data");
    let index = devbox_core::IndexDb::open(&f.svc.paths.index_db_path).expect("separate index");
    index.ensure_domain("notes",1,"CREATE TABLE notes_files(path TEXT PRIMARY KEY,title TEXT NOT NULL,hash TEXT NOT NULL);
      CREATE TABLE notes_vault(id BLOB NOT NULL);
      INSERT INTO notes_vault VALUES(x'01');
      INSERT INTO notes_files VALUES('day.md','오늘','a');").expect("notes");
    f.svc.use_pin_index(index, || vec![1]);
    f.chat("a", AgentState::Idle).await;
    f.write("a", |_, _, t| {
        t.project_id = Some("p".into());
        t.workdir = "/no-such-owned-pin-dir".into();
        Ok(())
    })
    .await;
    f
}

fn index(f: &Fixture) -> &devbox_core::IndexDb {
    &f.svc.pin_index.get().expect("configured index").db
}

fn target(kind: PinKind, id: &str) -> PinTarget {
    PinTarget {
        kind,
        id: id.into(),
    }
}

async fn add(f: &Fixture, t: &PinTarget) {
    f.svc
        .change_pin(ChangePin::Add { target: t.clone() })
        .await
        .expect("add");
}

#[tokio::test]
async fn pins_survive_restart_and_report_only_new_events_without_replaying_actions() {
    let f = fixture().await;
    let task = target(PinKind::Task, "a");
    let note = target(PinKind::Note, "day.md");
    let run = target(PinKind::Run, "r");
    let project = target(PinKind::Project, "p");
    for t in [&task, &note, &run, &project] {
        add(&f, t).await;
    }
    let again = f.again();
    again.use_pin_index(index(&f).clone(), || vec![1]);
    let before = again.pins().await.expect("restart");
    assert!(!before.items.iter().any(|i| i.missing));
    assert_eq!(before.items.len(), 4);
    assert!(before.items.iter().all(|item| item.changes.is_empty()));
    f.write("a", |tx, _, t| {
        t.state = AgentState::Waiting;
        t.activity_seq += 1;

        tx.execute(
            "UPDATE runtime_runs SET body=json_set(body,'$.run.state','failed')",
            [],
        )?;
        Ok(())
    })
    .await;
    index(&f)
        .write(|tx| tx.execute("UPDATE notes_files SET hash='b'", []))
        .await
        .expect("updated");
    let snapshot = f.svc.pins().await.expect("summary");
    for t in [&task, &note, &run, &project] {
        let pin = snapshot
            .items
            .iter()
            .find(|i| &i.target == t)
            .expect("target");
        assert!(!pin.changes.is_empty(), "{t:?}");
        if t == &task || t == &project {
            assert!(pin.changes.iter().any(|e| e.kind == PinFactKind::Question));
            assert!(pin.changes.iter().any(|e| e.kind == PinFactKind::Failure));
        }
    }
    let view = f.svc.pin_detail(note.clone()).await.expect("latest");
    let seen = ChangePin::Seen {
        target: note.clone(),
        version: view.version,
        expect: view.expect.expect("current"),
    };
    index(&f)
        .write(|tx| tx.execute("UPDATE notes_files SET hash='c'", []))
        .await
        .expect("changed while reading");
    assert!(f.svc.change_pin(seen).await.is_err());
    let view = f.svc.pin_detail(note.clone()).await.expect("refresh");
    let stamp = view.version;
    f.svc
        .change_pin(ChangePin::Seen {
            target: note.clone(),
            version: stamp.clone(),
            expect: view.expect.expect("current"),
        })
        .await
        .expect("seen");
    assert!(
        f.svc
            .pin_detail(note.clone())
            .await
            .expect("refresh")
            .changes
            .is_empty()
    );
    assert!(
        f.svc
            .change_pin(ChangePin::Remove {
                target: note,
                version: stamp
            })
            .await
            .is_err()
    );
}

#[tokio::test]
async fn missing_pin_can_be_removed_without_recreating_the_target() {
    let f = fixture().await;
    let note = target(PinKind::Note, "day.md");
    add(&f, &note).await;
    index(&f)
        .write(|tx| tx.execute("DELETE FROM notes_files WHERE path=?1", params!["day.md"]))
        .await
        .expect("moved");
    let view = f.svc.pin_detail(note.clone()).await.expect("missing");
    assert!(view.missing && view.expect.is_none());
    f.svc
        .change_pin(ChangePin::Remove {
            target: note,
            version: view.version,
        })
        .await
        .expect("forget");
    assert!(f.svc.pins().await.expect("empty").items.is_empty());
    assert!(
        f.svc
            .change_pin(ChangePin::Add {
                target: target(PinKind::Note, "../day.md")
            })
            .await
            .is_err()
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn inspecting_an_interest_checks_only_its_owned_folder_and_rejects_stale_files() {
    let f = fixture().await;
    let root = tempfile::tempdir().expect("folder");
    let init = std::process::Command::new("git")
        .arg("init")
        .arg("--quiet")
        .arg("--template=")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .current_dir(root.path())
        .status()
        .expect("git");
    assert!(init.success());
    let folder = root.path().to_str().expect("path").to_owned();
    f.svc
        .db
        .write(move |tx| {
            tx.execute(
                "UPDATE projects_projects SET path=?1 WHERE id='p'",
                [folder],
            )
        })
        .await
        .expect("path");
    let project = target(PinKind::Project, "p");
    let file = root.path().join("new.rs");
    std::fs::write(&file, b"a").expect("owned file");
    add(&f, &project).await;
    let head = f.svc.pins().await.expect("first screen");
    assert!(head.items[0].files_pending);
    std::fs::write(&file, b"edited").expect("edit");
    let view = f.svc.pin_detail(project.clone()).await.expect("compare");
    assert!(
        view.changes
            .iter()
            .any(|event| event.kind == PinFactKind::File && event.label == "new.rs"),
        "{view:?}"
    );
    std::fs::write(&file, b"later edit").expect("new edit");
    assert!(
        f.svc
            .change_pin(ChangePin::Seen {
                target: project,
                version: view.version,
                expect: view.expect.expect("snapshot")
            })
            .await
            .is_err()
    );
    assert_eq!(std::fs::read(file).expect("untouched"), b"later edit");
}

#[tokio::test]
async fn a_replaced_or_disabled_vault_cannot_take_over_a_pinned_note() {
    let f = fixture().await;
    let note = target(PinKind::Note, "day.md");
    add(&f, &note).await;
    let disabled = f.again();
    assert!(
        disabled
            .pin_detail(note.clone())
            .await
            .expect("offline")
            .missing
    );
    index(&f)
        .write(|tx| {
            tx.execute_batch(
                "UPDATE notes_vault SET id=x'02'; UPDATE notes_files SET title='other vault'",
            )
        })
        .await
        .expect("replace");
    let next = f.again();
    next.use_pin_index(index(&f).clone(), || vec![2]);
    let row = next.pin_detail(note).await.expect("different source");
    assert!(row.missing && row.expect.is_none());
    assert_ne!(row.label, "other vault");
}

#[tokio::test]
async fn a_damaged_pin_is_removable_by_row_identity_and_never_substitutes_another_run() {
    let f = fixture().await;
    let r = target(PinKind::Run, "r");
    add(&f, &r).await;
    add(&f, &target(PinKind::Note, "day.md")).await;
    f.svc
        .db
        .write(|tx| {
            tx.execute_batch(
                "UPDATE agents_pins SET body='broken' WHERE kind='note';
      UPDATE runtime_runs SET body=json_set(body,'$.run.id','someone-else')",
            )
        })
        .await
        .expect("damaged");
    let pins = f.svc.pins().await.expect("render remainder");
    assert_eq!(pins.items.len(), 2);
    assert!(pins.items.iter().all(|i| i.missing));
    let note = pins
        .items
        .into_iter()
        .find(|i| i.target.kind == PinKind::Note)
        .expect("note");
    f.svc
        .change_pin(ChangePin::Remove {
            target: note.target,
            version: note.version,
        })
        .await
        .expect("remove damaged");
    assert_eq!(f.svc.pins().await.expect("still pinned").items[0].target, r);
}

#[tokio::test]
async fn the_detail_shows_each_change_before_it_can_be_acknowledged() {
    let f = fixture().await;
    let project = target(PinKind::Project, "p");
    add(&f, &project).await;
    for i in 0..27 {
        f.chat(&format!("new{i}"), AgentState::Waiting).await;
    }
    let list = f.svc.pins().await.expect("list");
    assert_eq!(list.items[0].changes.len(), 24);
    assert!(list.items[0].expect.is_none());
    let detail = f.svc.pin_detail(project).await.expect("full changes");
    assert_eq!(
        detail
            .changes
            .iter()
            .filter(|change| change.kind == PinFactKind::Question)
            .count(),
        27
    );
    assert!(detail.expect.is_some());
}
