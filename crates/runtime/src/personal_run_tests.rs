//! What a personal start checks before anything runs. Real units are in the CLI tests.
use crate::{personal::FolderCheck, service_tests::Fixture, *};
use devbox_core::{Env, Instance, Paths};
use devbox_protocol::Fail;
use std::{path::Path, sync::Arc};

struct Home(String);
impl Env for Home {
    fn var(&self, key: &str) -> Option<String> {
        matches!(key, "HOME" | "XDG_RUNTIME_DIR").then(|| self.0.clone())
    }
    fn uid(&self) -> u32 {
        1000
    }
}

/// A fixture that could launch: it has the instance's captured environment.
pub(crate) async fn fixture() -> Fixture {
    fixture_with(FolderCheck::default()).await
}

async fn fixture_with(folders: FolderCheck) -> Fixture {
    let mut f = Fixture::new().await;
    let paths = Paths::resolve(
        Instance::parse("test-personal").expect("instance"),
        &Home(f.root.path().display().to_string()),
    )
    .expect("paths");
    std::fs::create_dir_all(&paths.instance_config_dir).expect("owned config folder");
    std::fs::write(paths.instance_config_dir.join("env"), "").expect("owned env");
    let mut runs = RuntimeService::new(f.db.clone(), f.hub.clone(), f.projects.clone())
        .with_execution(ExecutionConfig::new(paths));
    runs.folders = folders;
    f.runs = Arc::new(runs);
    f
}

pub(crate) fn folder(f: &Fixture, name: &str) -> String {
    let path = f.root.path().join(name);
    std::fs::create_dir_all(&path).expect("owned folder");
    path.canonicalize()
        .expect("fixture folder")
        .display()
        .to_string()
}

pub(crate) async fn save(f: &Fixture, id: &str, cwd: &str, dependencies: &[&str]) {
    f.runs
        .define(DefineRun {
            expect: None,
            owner: Some(RunOwner::Personal),
            project_id: None,
            def: RunDef::Task(TaskDef {
                id: id.into(),
                command: "true".into(),
                cwd: Some(cwd.into()),
                depends_on: dependencies.iter().map(|id| (*id).to_owned()).collect(),
                ..Default::default()
            }),
            save_to: SaveTo::ThisPc,
            expected: None,
        })
        .await
        .expect("personal definition");
}

async fn prepare(
    f: &Fixture,
    id: &str,
    worktree: Option<&str>,
) -> Result<PreparedGraph, RuntimeError> {
    f.runs
        .authorize_run_graph(&StartRun {
            owner: Some(RunOwner::Personal),
            project_id: None,
            id: id.into(),
            worktree: worktree.map(Into::into),
        })
        .await
        .map_err(|error| match error {
            Fail::Domain(error) => error,
            Fail::Internal(error) => panic!("internal error: {error}"),
        })
}

async fn assert_changed(f: &Fixture, step: &str, stored: &str) {
    let started = f.runs.start(StartRun {
        owner: Some(RunOwner::Personal),
        project_id: None,
        id: "last".into(),
        worktree: None,
    });
    match started.await {
        Err(Fail::Domain(RuntimeError::FolderChanged { id, path })) => {
            assert_eq!((id.as_str(), path.as_str()), (step, stored));
        }
        other => panic!("{step}: {other:?}"),
    }
}

fn link(target: &str, at: &str) {
    std::os::unix::fs::symlink(target, at).expect("owned link");
}

#[tokio::test]
async fn a_personal_start_prepares_in_the_stored_folders() {
    let f = fixture().await;
    let (first, last) = (folder(&f, "first"), folder(&f, "last"));
    save(&f, "first", &first, &[]).await;
    save(&f, "last", &last, &["first"]).await;
    let graph = prepare(&f, "last", None).await.expect("prepared");
    assert_eq!(graph.ids(), ["first", "last"]);
    assert_eq!(graph.owner, RunOwner::Personal);
    let folders: Vec<_> = graph
        .nodes
        .iter()
        .map(|def| match def {
            RunDef::Task(def) => def.cwd.clone().expect("folder"),
            other => panic!("not a task: {other:?}"),
        })
        .collect();
    assert_eq!(folders, [first, last]);

    assert!(matches!(
        prepare(&f, "last", Some("feature")).await,
        Err(RuntimeError::DefInvalid { .. })
    ));
    assert!(matches!(
        prepare(&f, "gone", None).await,
        Err(RuntimeError::DefInvalid { .. })
    ));
    // A schedule has no folder of its own; it is refused as one, like a project's.
    f.runs
        .define(DefineRun {
            expect: None,
            owner: Some(RunOwner::Personal),
            project_id: None,
            def: RunDef::Schedule(ScheduleDef {
                id: "nightly".into(),
                task: "last".into(),
                cron: "0 3 * * *".into(),
                tz: None,
                missed: MissedPolicy::Skip,
            }),
            save_to: SaveTo::ThisPc,
            expected: None,
        })
        .await
        .expect("personal schedule");
    match prepare(&f, "nightly", None).await.map(|graph| graph.nodes) {
        Err(RuntimeError::DefInvalid { reason, .. }) => {
            assert_eq!(reason, "schedules are started by the scheduler");
        }
        other => panic!("a schedule: {other:?}"),
    }
}

#[tokio::test]
async fn a_replaced_folder_starts_nothing() {
    let f = fixture().await;
    let elsewhere = folder(&f, "elsewhere");
    folder(&f, "elsewhere/inner");
    let (first, middle) = (folder(&f, "first"), folder(&f, "middle/inner"));
    let last = folder(&f, "last");
    save(&f, "first", &first, &[]).await;
    save(&f, "middle", &middle, &["first"]).await;
    save(&f, "last", &last, &["middle"]).await;

    // Only a later step's folder: that step is named.
    std::fs::remove_dir(&last).expect("owned folder");
    assert_changed(&f, "last", &last).await;
    link(&elsewhere, &last);
    assert_changed(&f, "last", &last).await;
    std::fs::remove_file(&last).expect("owned link");
    std::fs::write(&last, "a file now").expect("owned file");
    assert_changed(&f, "last", &last).await;
    std::fs::remove_file(&last).expect("owned file");
    folder(&f, "last");

    // A link in the middle of the path leads elsewhere as well.
    let parent = Path::new(&middle).parent().expect("parent").to_owned();
    std::fs::rename(&parent, f.root.path().join("middle-old")).expect("owned folder");
    link(&elsewhere, parent.to_str().expect("UTF-8"));
    assert_changed(&f, "middle", &middle).await;

    let rows: u32 =
        f.db.read(|tx| tx.query_row("SELECT count(*) FROM runtime_runs", [], |row| row.get(0)))
            .await
            .expect("runs");
    assert_eq!(rows, 0);
}

#[tokio::test]
async fn a_personal_folder_that_does_not_answer_counts_as_changed() {
    let f = fixture_with(FolderCheck {
        wait: std::time::Duration::from_millis(100),
        silent: true,
    })
    .await;
    let work = folder(&f, "work");
    save(&f, "last", &work, &[]).await;
    assert_changed(&f, "last", &work).await;
}

#[tokio::test]
async fn review_later_folder_must_still_be_enterable() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture().await;
    let last = folder(&f, "last");
    save(&f, "first", &folder(&f, "first"), &[]).await;
    save(&f, "last", &last, &["first"]).await;
    std::fs::set_permissions(&last, std::fs::Permissions::from_mode(0o600)).expect("revoke");
    let answer = prepare(&f, "last", None).await;
    std::fs::set_permissions(&last, std::fs::Permissions::from_mode(0o700)).expect("restore");
    assert!(matches!(answer,Err(RuntimeError::FolderChanged{id,..}) if id=="last"));
}

#[tokio::test]
async fn review_library_becoming_private_blocks_the_whole_graph() {
    let f = fixture().await;
    let last = folder(&f, "library");
    save(&f, "first", &folder(&f, "first"), &[]).await;
    save(&f, "last", &last, &["first"]).await;
    let bin = &f.runs.execution().expect("configured").paths.bin_dir;
    std::fs::create_dir_all(bin.parent().expect("parent")).expect("fixture parent");
    std::os::unix::fs::symlink(&last, bin).expect("new private root");
    assert!(
        matches!(prepare(&f,"last",None).await,Err(RuntimeError::FolderChanged{id,..}) if id=="last")
    );
}
