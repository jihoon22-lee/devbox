//! Personal definitions: stored, checked and listed. Nothing starts them yet.
use crate::{
    overview_tests::{add, all, ask, ids, put, schedule, service, stored, task},
    service_tests::Fixture,
    *,
};
use devbox_core::{Env, Instance, Paths};
use devbox_protocol::Fail;
use std::{os::unix::fs::PermissionsExt, sync::Arc, time::Duration};

struct Home(String);
impl Env for Home {
    fn var(&self, key: &str) -> Option<String> {
        matches!(key, "HOME" | "XDG_RUNTIME_DIR").then(|| self.0.clone())
    }
    fn uid(&self) -> u32 {
        1000
    }
}

/// A fixture whose service knows Devbox's own folders, all inside its temporary one.
async fn fixture() -> (Fixture, Paths) {
    let mut f = Fixture::new().await;
    let paths = Paths::resolve(
        Instance::parse("test-personal").expect("instance"),
        &Home(f.root.path().display().to_string()),
    )
    .expect("paths");
    std::fs::create_dir_all(&paths.data_dir).expect("owned data folder");
    f.runs = Arc::new(
        RuntimeService::new(f.db.clone(), f.hub.clone(), f.projects.clone())
            .with_execution(ExecutionConfig::new(paths.clone())),
    );
    (f, paths)
}

/// A folder of the fixture, by its real path.
fn folder(f: &Fixture, name: &str) -> String {
    let path = f.root.path().join(name);
    std::fs::create_dir_all(&path).expect("owned folder");
    path.canonicalize()
        .expect("fixture folder")
        .display()
        .to_string()
}

fn task_in(id: &str, command: &str, cwd: &str) -> RunDef {
    RunDef::Task(TaskDef {
        id: id.into(),
        command: command.into(),
        cwd: Some(cwd.into()),
        ..Default::default()
    })
}

fn after(def: RunDef, dependencies: &[&str]) -> RunDef {
    let RunDef::Task(mut def) = def else {
        panic!("a task");
    };
    def.depends_on = dependencies.iter().map(|id| (*id).to_owned()).collect();
    RunDef::Task(def)
}

async fn save(
    f: &Fixture,
    def: RunDef,
    expected: Option<&Definition>,
) -> Result<Definition, RuntimeError> {
    f.runs
        .define(DefineRun {
            expect: None,
            owner: Some(RunOwner::Personal),
            project_id: None,
            def,
            save_to: SaveTo::ThisPc,
            expected: expected.cloned(),
        })
        .await
        .map(|result| result.definition)
        .map_err(domain)
}

async fn delete(f: &Fixture, id: &str, expected: Option<&Definition>) -> Result<(), RuntimeError> {
    f.runs
        .undefine(UndefineRun {
            owner: Some(RunOwner::Personal),
            project_id: None,
            id: id.into(),
            expected: expected.cloned(),
        })
        .await
        .map(|_| ())
        .map_err(domain)
}

fn domain(error: Fail<RuntimeError>) -> RuntimeError {
    match error {
        Fail::Domain(error) => error,
        Fail::Internal(error) => panic!("internal error: {error}"),
    }
}

async fn list(f: &Fixture, owner: RunOwner) -> DefinitionList {
    f.runs
        .list(ListRuns {
            owner: Some(owner),
            project_id: None,
            cursor: None,
        })
        .await
        .expect("list")
}

async fn defs(f: &Fixture, owner: RunOwner) -> Vec<Definition> {
    list(f, owner).await.defs
}

/// Stores personal definitions past the checks, to reach a count quickly.
async fn keep(f: &Fixture, definitions: Vec<RunDef>) {
    f.db.write(move |tx| {
        for def in &definitions {
            crate::store::define(tx, &RunOwner::Personal, def)?;
        }
        Ok(())
    })
    .await
    .expect("stored definitions");
}

fn code(error: &RuntimeError) -> String {
    serde_json::to_value(error).expect("error json")["code"]
        .as_str()
        .expect("code")
        .to_owned()
}

fn reason(error: RuntimeError) -> String {
    match error {
        RuntimeError::DefInvalid { reason, .. } => reason,
        other => panic!("not an invalid definition: {other:?}"),
    }
}

#[tokio::test]
async fn the_same_id_lives_in_personal_and_two_projects() {
    let (f, _) = fixture().await;
    let second = add(&f, "two").await;
    let projects = [f.project.clone(), second];
    let files = ["repo", "two"].map(|name| f.root.path().join(name).join(".devbox/devbox.toml"));
    for project in &projects {
        f.runs
            .define(DefineRun {
                expected: None,
                owner: None,
                project_id: Some(project.clone()),
                def: task("build"),
                save_to: SaveTo::Project,
                expect: None,
            })
            .await
            .expect("project definition");
    }
    let snapshot = async || {
        let mut seen = Vec::new();
        for (project, file) in projects.iter().zip(&files) {
            let owner = RunOwner::Project {
                id: project.clone(),
            };
            seen.push((
                defs(&f, owner).await,
                std::fs::read(file).expect("devbox.toml"),
            ));
        }
        seen
    };
    let before = snapshot().await;
    let work = folder(&f, "work");

    let first = save(&f, task_in("build", "make", &work), None)
        .await
        .expect("personal definition");
    assert_eq!(
        defs(&f, RunOwner::Personal).await,
        std::slice::from_ref(&first)
    );
    assert_eq!(snapshot().await, before);
    let second = save(&f, task_in("build", "make all", &work), Some(&first))
        .await
        .expect("personal edit");
    assert_eq!(snapshot().await, before);
    delete(&f, "build", Some(&second))
        .await
        .expect("personal delete");
    assert_eq!(defs(&f, RunOwner::Personal).await, []);
    assert_eq!(snapshot().await, before);
}

#[tokio::test]
async fn a_folder_is_stored_as_its_real_path() {
    let (f, paths) = fixture().await;
    let real = folder(&f, "real");
    let link = f.root.path().join("link");
    std::os::unix::fs::symlink(&real, &link).expect("fixture link");
    let link = link.display().to_string();

    let selected = f
        .runs
        .resolve_folder(ExecutionFolder { path: link.clone() })
        .await
        .expect("resolved");
    assert_eq!(selected.path, real);
    assert!(matches!(
        save(&f, task_in("linked", "true", &link), None).await,
        Err(RuntimeError::FolderChanged { .. })
    ));
    let kept = save(&f, task_in("linked", "true", &selected.path), None)
        .await
        .expect("a folder through a link");
    assert_eq!(kept.def, task_in("linked", "true", &real));
    assert_eq!(defs(&f, RunOwner::Personal).await, [kept]);

    let file = f.root.path().join("file");
    std::fs::write(&file, "not a folder").expect("fixture file");
    let closed = folder(&f, "closed");
    std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o600))
        .expect("fixture mode");
    let data = paths.data_dir.display().to_string();
    let data_link = f.root.path().join("data-link");
    std::os::unix::fs::symlink(&data, &data_link).expect("fixture link");
    let mut answers = Vec::new();
    for path in [
        "relative".into(),
        String::new(),
        file.display().to_string(),
        f.root.path().join("missing").display().to_string(),
        closed.clone(),
        data,
        data_link.display().to_string(),
    ] {
        let error = save(&f, task_in("refused", "true", &path), None).await;
        answers.push(code(&error.expect_err("a refused folder")));
    }
    std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o700))
        .expect("fixture mode");
    let mut expected = vec!["runtime.folder_invalid"; 5];
    expected.extend(["runtime.folder_private"; 2]);
    assert_eq!(answers, expected);
    let without = save(&f, task("without"), None).await;
    assert_eq!(
        without,
        Err(RuntimeError::FolderInvalid {
            path: String::new()
        })
    );
    assert_eq!(defs(&f, RunOwner::Personal).await.len(), 1);

    // A folder that does not answer holds up its own save only.
    let runs = f.runs.clone();
    let define = DefineRun {
        expected: None,
        owner: Some(RunOwner::Personal),
        project_id: None,
        def: task_in("silent", "true", &real),
        save_to: SaveTo::ThisPc,
        expect: None,
    };
    let silent = tokio::spawn(
        crate::personal::SILENT_FOLDER.scope((), async move { runs.define(define).await }),
    );
    tokio::task::yield_now().await;
    // A generous bound for a loaded machine; the unfinished save below is the proof.
    let listed = tokio::time::timeout(Duration::from_secs(10), list(&f, RunOwner::Personal))
        .await
        .expect("a list during the check");
    assert_eq!(listed.defs.len(), 1);
    assert!(listed.shadowed.is_empty());
    assert!(matches!(
        listed.trust,
        devbox_projects::TrustPreviewStatus::NotRequired
    ));
    assert!(!silent.is_finished());
    let error = tokio::time::timeout(Duration::from_secs(20), silent)
        .await
        .expect("the check gives up")
        .expect("task")
        .expect_err("a silent folder");
    assert_eq!(domain(error), RuntimeError::FolderInvalid { path: real });
}

#[tokio::test]
async fn a_personal_definition_takes_no_project_setting() {
    let (f, _) = fixture().await;
    let work = folder(&f, "work");
    let to_project = f
        .runs
        .define(DefineRun {
            expected: None,
            owner: Some(RunOwner::Personal),
            project_id: None,
            def: task_in("t", "true", &work),
            save_to: SaveTo::Project,
            expect: None,
        })
        .await
        .expect_err("a project file");
    let windows = RunDef::Task(TaskDef {
        id: "t".into(),
        command: "true".into(),
        cwd: Some(work.clone()),
        target: RunTarget::Windows,
        ..Default::default()
    });
    let worktree = RunDef::Service(ServiceDef {
        id: "s".into(),
        command: "true".into(),
        cwd: Some(work),
        worktree: Some("main".into()),
        ..Default::default()
    });
    for error in [
        domain(to_project),
        save(&f, windows, None).await.expect_err("Windows"),
        save(&f, worktree, None).await.expect_err("worktree"),
    ] {
        assert_eq!(code(&error), "runtime.def_invalid");
    }
    assert_eq!(defs(&f, RunOwner::Personal).await, []);
}

#[tokio::test]
async fn an_unseen_change_is_not_overwritten() {
    let (f, _) = fixture().await;
    let work = folder(&f, "work");
    let seen = save(&f, task_in("build", "old", &work), None)
        .await
        .expect("definition");
    let first = save(&f, task_in("build", "first", &work), Some(&seen))
        .await
        .expect("the first window");
    let second = save(&f, task_in("build", "second", &work), Some(&seen)).await;
    assert_eq!(second, Err(RuntimeError::DefinitionChanged));
    assert_eq!(
        defs(&f, RunOwner::Personal).await,
        std::slice::from_ref(&first)
    );

    let again = save(&f, task_in("build", "new", &work), None).await;
    assert_eq!(
        again,
        Err(RuntimeError::DefinitionExists { id: "build".into() })
    );
    let stale = delete(&f, "build", Some(&seen)).await;
    assert_eq!(stale, Err(RuntimeError::DefinitionChanged));
    assert_eq!(
        defs(&f, RunOwner::Personal).await,
        std::slice::from_ref(&first)
    );

    delete(&f, "build", Some(&first)).await.expect("delete");
    let gone = save(&f, task_in("build", "late", &work), Some(&first)).await;
    assert_eq!(gone, Err(RuntimeError::DefinitionChanged));
    assert_eq!(defs(&f, RunOwner::Personal).await, []);
}

#[tokio::test]
async fn personal_dependencies_stay_personal() {
    let (f, _) = fixture().await;
    let work = folder(&f, "work");
    f.define("build", "make", SaveTo::ThisPc).await;
    let needs = after(task_in("test", "true", &work), &["build"]);
    let missing = save(&f, needs.clone(), None).await.expect_err("missing");
    assert!(reason(missing).contains("missing dependency: build"));

    let build = save(&f, task_in("build", "make", &work), None)
        .await
        .expect("personal build");
    save(&f, needs, None).await.expect("personal test");
    let cycle = after(task_in("build", "make", &work), &["test"]);
    let cycle = save(&f, cycle, Some(&build)).await.expect_err("cycle");
    assert!(reason(cycle).contains("dependency cycle"));
    let needed = delete(&f, "build", Some(&build)).await.expect_err("needed");
    assert!(reason(needed).contains("missing dependency: build"));
    save(&f, service("web"), None).await.expect_err("no folder");
    let web = RunDef::Service(ServiceDef {
        id: "web".into(),
        command: "true".into(),
        cwd: Some(work),
        ..Default::default()
    });
    save(&f, web, None).await.expect("service");
    let wrong = save(&f, schedule("nightly", "web"), None).await;
    assert!(reason(wrong.expect_err("a service")).contains("invalid dependency kind"));
    let kept: Vec<_> = defs(&f, RunOwner::Personal)
        .await
        .into_iter()
        .map(|d| d.def.id().to_owned())
        .collect();
    assert_eq!(kept, ["build", "test", "web"]);
}

#[tokio::test]
async fn the_two_hundred_first_definition_is_refused() {
    let (f, _) = fixture().await;
    let work = folder(&f, "work");
    let mut stored: Vec<_> = (0..199)
        .map(|n| task_in(&format!("task-{n:03}"), "true", &work))
        .collect();
    stored.push(schedule("nightly", "task-000"));
    keep(&f, stored).await;

    let limit = Err(RuntimeError::DefinitionLimit { limit: 200 });
    let new = task_in("one-more", "true", &work);
    assert_eq!(save(&f, new.clone(), None).await, limit);
    assert_eq!(save(&f, schedule("weekly", "task-000"), None).await, limit);
    let seen = Definition {
        source: DefinitionSource::ThisPc,
        def: task_in("task-001", "true", &work),
    };
    save(&f, task_in("task-001", "false", &work), Some(&seen))
        .await
        .expect("an edit at the limit");
    delete(&f, "task-002", None).await.expect("delete");
    save(&f, new, None).await.expect("room again");
}

#[tokio::test]
async fn overview_shows_personal_rows_first() {
    let (f, _) = fixture().await;
    let outside = folder(&f, "outside-folder");
    let inside = folder(&f, "repo/inside");
    save(&f, task_in("zz-mine", "secret-command", &outside), None)
        .await
        .expect("personal task");
    save(&f, schedule("nightly", "zz-mine"), None)
        .await
        .expect("personal schedule");
    f.define("aa-theirs", "true", SaveTo::ThisPc).await;
    let personal_run = |id: &str, definition: &str, cwd: &str| {
        let mut row = stored(id, "", definition, 1, RunKind::Task, RunState::Running);
        row.run.project_id = None;
        row.source_cwd = Some(cwd.into());
        row
    };
    put(
        &f,
        vec![
            personal_run("out", "zz-mine", &outside),
            personal_run("in", "gone", &inside),
        ],
    )
    .await;

    let everything = ask(&f, all()).await;
    assert_eq!(
        ids(&everything),
        ["zz-mine", "aa-theirs", "nightly", "gone"]
    );
    let unlinked = OverviewQuery {
        scope: OverviewScope::Unlinked,
        ..all()
    };
    let unlinked = ask(&f, unlinked).await;
    assert_eq!(ids(&unlinked), ["zz-mine", "nightly", "gone"]);
    assert!(unlinked.rows.iter().all(|r| r.owner == RunOwner::Personal));
    assert!(unlinked.rows[1].schedule.is_some());
    let folders: Vec<_> = unlinked
        .rows
        .iter()
        .filter_map(|r| r.run.as_ref()?.folder.clone())
        .collect();
    assert_eq!(
        folders,
        [RunFolder::Outside, RunFolder::Project { path: inside }]
    );
    for answer in [&everything, &unlinked] {
        let json = serde_json::to_string(answer).expect("overview json");
        assert!(!json.contains("secret-command"), "{json}");
        assert!(!json.contains("outside-folder"), "{json}");
    }
    let scoped = OverviewQuery {
        scope: OverviewScope::Project {
            id: f.project.clone(),
        },
        ..all()
    };
    assert_eq!(ids(&ask(&f, scoped).await), ["aa-theirs"]);

    f.runs
        .undefine(UndefineRun {
            owner: None,
            project_id: Some(f.project.clone()),
            id: "aa-theirs".into(),
            expected: None,
        })
        .await
        .expect("nothing keeps the project");
    f.projects
        .remove(devbox_projects::RemoveProject {
            id: f.project.clone(),
        })
        .await
        .expect("no project left");
    assert_eq!(ids(&ask(&f, all()).await), ["zz-mine", "nightly", "gone"]);

    // Definitions that no longer fit together say so for their owner.
    keep(&f, vec![after(task("broken"), &["nothing"])]).await;
    let broken = ask(&f, all()).await;
    assert_eq!(broken.unavailable.len(), 1);
    assert_eq!(broken.unavailable[0].owner, RunOwner::Personal);
    assert!(matches!(
        broken.unavailable[0].reason,
        UnavailableReason::Definition { .. }
    ));
}

async fn runs(f: &Fixture, cursor: Option<RunsCursor>) -> RunsResult {
    f.runs
        .runs(RunsQuery {
            owner: Some(RunOwner::Personal),
            project_id: None,
            agent_id: None,
            def_id: None,
            limit: 256,
            cursor,
        })
        .await
        .expect("personal runs")
}

fn personal(id: &str, started_ms: u64) -> crate::run_store::StoredRun {
    let mut row = stored(id, "", "mine", started_ms, RunKind::Task, RunState::Exited);
    row.run.project_id = None;
    row
}

#[tokio::test]
async fn personal_history_is_found_behind_newer_project_runs() {
    let (f, _) = fixture().await;
    keep(&f, vec![task_in("mine", "true", &folder(&f, "work"))]).await;
    let mut rows = vec![personal("old", 1)];
    rows.extend((0..256).map(|n| {
        stored(
            &format!("theirs-{n:03}"),
            &f.project,
            "build",
            10 + n,
            RunKind::Task,
            RunState::Exited,
        )
    }));
    put(&f, rows).await;

    let history = runs(&f, None).await;
    assert_eq!(history.items.len(), 1);
    assert_eq!(history.items[0].id, "old");
    let unlinked = OverviewQuery {
        scope: OverviewScope::Unlinked,
        ..all()
    };
    let overview = ask(&f, unlinked).await;
    assert_eq!(ids(&overview), ["mine"]);
    let shown = overview.rows[0].run.as_ref().expect("its newest run");
    assert_eq!(shown.run.id, "old");

    // Runs of one moment are split between two pages by their IDs.
    let same = (0..256).map(|n| personal(&format!("same-{n:03}"), 1));
    put(&f, same.collect()).await;
    let first = runs(&f, Some(RunsCursor::Newest)).await;
    let rest = runs(&f, Some(first.next_cursor.expect("a second page"))).await;
    assert_eq!((first.items.len(), rest.items.len()), (256, 1));
    let seen: std::collections::BTreeSet<_> = first
        .items
        .iter()
        .chain(&rest.items)
        .map(|r| &r.id)
        .collect();
    assert_eq!(seen.len(), 257);
}

#[path = "definition_review_tests.rs"]
mod review;
