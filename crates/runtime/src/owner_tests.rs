//! Requests and records name an owner; what a project does stays as it was.
use crate::{
    owner_schema_tests::{Records, migrations, open},
    run_store::StoredRun,
    service_tests::Fixture,
    *,
};
use devbox_core::{Hub, current_rev};
use devbox_projects::ProjectsService;
use devbox_protocol::Fail;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::sync::Arc;

fn query<T: DeserializeOwned>(value: &Value) -> Result<T, String> {
    serde_json::from_value(value.clone()).map_err(|error| error.to_string())
}

fn answered<T: Serialize>(result: Result<T, Fail<RuntimeError>>) -> Result<Value, String> {
    match result {
        Ok(value) => {
            let mut value = serde_json::to_value(value).map_err(|error| error.to_string())?;
            if let Some(map) = value.as_object_mut() {
                map.remove("rev");
            }
            Ok(value)
        }
        Err(Fail::Domain(error)) => Err(serde_json::to_value(error).expect("error json")["code"]
            .as_str()
            .expect("code")
            .to_owned()),
        Err(Fail::Internal(error)) => Err(error),
    }
}

async fn call(runs: &RuntimeService, method: &str, params: &Value) -> Result<Value, String> {
    match method {
        "list" => answered(runs.list(query(params)?).await),
        "define" => answered(runs.define(query(params)?).await),
        "undefine" => answered(runs.undefine(query(params)?).await),
        // Without an execution runtime nothing can be launched.
        "start" => answered(
            runs.authorize_run_graph(&query(params)?)
                .await
                .map(|graph| graph.ids().join(",")),
        ),
        "schedules" => answered(runs.schedules(query(params)?).await),
        "runs" => answered(runs.runs(query(params)?).await),
        other => panic!("unknown method {other}"),
    }
}

fn with(base: &Value, project_id: Option<&str>, owner: Option<Value>) -> Value {
    let mut params = base.clone();
    if let Some(id) = project_id {
        params["projectId"] = json!(id);
    }
    if let Some(owner) = owner {
        params["owner"] = owner;
    }
    params
}

async fn local_rows(f: &Fixture) -> (Vec<(String, String, String)>, u64) {
    f.db.read(|tx| {
        let rows = tx
            .prepare("SELECT owner,id,body FROM runtime_definitions ORDER BY owner,id")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok((rows, current_rev(tx)?))
    })
    .await
    .expect("local definitions")
}

/// Two runs of the fixture's project and, newer, one of another project.
async fn stored_runs(f: &Fixture) {
    let other = f.root.path().join("other");
    std::fs::create_dir(&other).expect("owned project");
    let other = f
        .projects
        .add(devbox_projects::AddProject {
            path: other.display().to_string(),
        })
        .await
        .expect("register")
        .id;
    let project = f.project.clone();
    f.db.write(move |tx| {
        for (id, project, at) in [
            ("mine-1", &project, 1),
            ("mine-2", &project, 2),
            ("other", &other, 3),
        ] {
            let body = json!({"restart": "no", "start_limit_notified": false, "run": {
                "id": id, "projectId": project, "defId": "kept", "kind": "task",
                "state": "exited", "startedMs": at, "restarts": 0, "unit": id, "ready": false,
            }});
            tx.execute(
                "INSERT INTO runtime_runs(id,owner,project_id,started_ms,body) VALUES(?1,?2,?3,?4,?5)",
                rusqlite::params![id, format!("project:{project}"), project, at, body.to_string()],
            )?;
        }
        Ok(())
    })
    .await
    .expect("stored runs");
}

fn run_ids<E: std::fmt::Debug>(answer: Result<&Value, E>) -> Vec<String> {
    answer.expect("runs")["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|run| run["id"].as_str().expect("id").to_owned())
        .collect()
}

fn requests() -> [(&'static str, Value); 6] {
    let def = json!({"kind": "task", "id": "added", "command": "true"});
    [
        ("list", json!({})),
        ("define", json!({"def": def, "saveTo": "thisPc"})),
        ("undefine", json!({"id": "kept"})),
        ("start", json!({"id": "kept"})),
        ("schedules", json!({})),
        ("runs", json!({})),
    ]
}

#[tokio::test]
async fn requests_accept_an_owner_or_a_project() {
    let f = Fixture::new().await;
    f.define("kept", "true", SaveTo::ThisPc).await;
    stored_runs(&f).await;
    let id = f.project.clone();
    let owner = json!({"kind": "project", "id": id});
    let other = json!({"kind": "project", "id": "another"});

    for (method, base) in requests() {
        let before = local_rows(&f).await;
        for different in [other.clone(), json!({"kind": "personal"})] {
            let params = with(&base, Some(&id), Some(different));
            let error = call(&f.runs, method, &params).await.expect_err(method);
            assert_eq!(error, "runtime.owner_conflict", "{method} {params}");
        }
        assert_eq!(local_rows(&f).await, before, "{method}");

        let spellings = [
            with(&base, Some(&id), None),
            with(&base, None, Some(owner.clone())),
            with(&base, Some(&id), Some(owner.clone())),
        ];
        let mut answers = Vec::new();
        for params in &spellings {
            // Each spelling starts from the same definitions.
            if method == "undefine" {
                f.define("kept", "true", SaveTo::ThisPc).await;
            }
            let answer = call(&f.runs, method, params).await;
            assert!(answer.is_ok(), "{method} {params}: {answer:?}");
            answers.push(answer);
        }
        assert_eq!(answers[0], answers[1], "{method}");
        assert_eq!(answers[0], answers[2], "{method}");
        if method == "undefine" {
            f.define("kept", "true", SaveTo::ThisPc).await;
        }

        let none = call(&f.runs, method, &base).await;
        if method == "runs" {
            assert_eq!(run_ids(answers[0].as_ref()), ["mine-2", "mine-1"]);
            assert_eq!(run_ids(none.as_ref()), ["other", "mine-2", "mine-1"]);
        } else {
            assert_eq!(none, Err("runtime.owner_required".into()), "{method}");
        }
    }
}

#[tokio::test]
async fn a_cursor_opened_with_a_project_continues_with_its_owner() {
    let f = Fixture::new().await;
    stored_runs(&f).await;
    let first = json!({"projectId": f.project, "limit": 1, "cursor": {"at": "newest"}});
    let first = call(&f.runs, "runs", &first).await;
    let first = first.expect("first page");
    let rest =
        json!({"owner": {"kind": "project", "id": f.project}, "cursor": first["nextCursor"]});
    let rest = call(&f.runs, "runs", &rest).await;
    assert_eq!(run_ids(rest.as_ref()), ["mine-1"]);
}

/// Definitions are in `personal_tests.rs`, starting in `personal_run_tests.rs`, schedules in
/// `personal_schedule_tests.rs`.
#[tokio::test]
async fn personal_requests_leave_project_definitions_alone() {
    let f = Fixture::new().await;
    f.define("kept", "true", SaveTo::ThisPc).await;
    let before = local_rows(&f).await;
    for (method, base) in requests() {
        if matches!(method, "define" | "undefine") {
            continue;
        }
        let params = with(&base, None, Some(json!({"kind": "personal"})));
        let answer = call(&f.runs, method, &params).await;
        match method {
            "list" => {
                let list = answer.expect("personal list");
                assert_eq!(list["defs"], json!([]));
                assert_eq!(list["runs"], json!([]));
            }
            "runs" | "schedules" => assert_eq!(answer.expect(method)["items"], json!([])),
            // There is no personal `kept`, and the project's is not used in its place.
            "start" => assert_eq!(answer, Err("runtime.def_invalid".into())),
            other => panic!("unexpected method {other}"),
        }
    }
    assert_eq!(local_rows(&f).await, before);
}

#[tokio::test]
async fn a_project_run_reads_as_before() {
    let records = Records::load().await;
    let rows = records.records["runtime_runs"].as_array().expect("runs");
    let mut unchanged = 0;
    for row in rows {
        let body = row["body"].as_str().expect("body");
        let stored: StoredRun = serde_json::from_str(body).expect("1.0.5 run");
        let written = serde_json::to_string(&stored).expect("body");
        let old: Value = serde_json::from_str(body).expect("json");
        if old.get("source_cwd").is_some() {
            assert_eq!(written, body);
            unchanged += 1;
            continue;
        }
        // An older body gains the fields it never had, all of them null.
        let mut new: Value = serde_json::from_str(&written).expect("json");
        let new = new.as_object_mut().expect("run");
        new.retain(|key, value| {
            let added = old.get(key).is_none();
            assert!(!added || value.is_null(), "{key}: {value}");
            !added
        });
        assert_eq!(Value::Object(new.clone()), old);
    }
    assert!(unchanged > 0, "no body was compared byte for byte");
}

#[tokio::test]
async fn project_notice_ids_do_not_change() {
    let records = Records::load().await;
    let db = open(records.dir.path(), &migrations(MIGRATIONS)).expect("upgrade");
    let hub = Arc::new(Hub::new());
    let projects = Arc::new(ProjectsService::new(
        db.clone(),
        hub.clone(),
        records.dir.path().into(),
        vec![],
    ));
    let notices = RuntimeService::new(db, hub, projects)
        .pending_schedule_notices()
        .await
        .expect("notices");
    let ids: Vec<_> = notices.items.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "schedule-e5f68596517d4f1ebf3ecabc083c74fe-nightly-1900000800000",
            "schedule-e5f68596517d4f1ebf3ecabc083c74fe-weekly-1900006260000",
        ]
    );
}

/// A personal row must not fail a query that every project shares.
#[tokio::test]
async fn one_personal_row_does_not_fail_what_projects_read() {
    let f = crate::personal_run_tests::fixture().await;
    let paths = f.runs.execution().expect("config").paths.clone();
    let project = f.project.clone();
    f.db.write(move |tx| {
        for (id, owner, project) in [
            ("mine", "personal".to_owned(), None),
            ("theirs", format!("project:{project}"), Some(&project)),
        ] {
            let body = json!({"run": {"id":id,"projectId":project,"state": "running", "defId": "task", "unit": launch::unit_name(id,&paths)}});
            tx.execute(
                "INSERT INTO runtime_runs(id,owner,project_id,started_ms,body) VALUES(?1,?2,?3,1,?4)",
                rusqlite::params![id, owner, project, body.to_string()],
            )?;
            tx.execute(
                "INSERT INTO runtime_schedule_state(owner,project_id,id,definition,cursor_ms,approval_stamp,trust_notice_at_ms) VALUES(?1,?2,'nightly','{}',0,'',1)",
                rusqlite::params![owner, project],
            )?;
        }
        Ok(())
    })
    .await
    .expect("rows");

    let live = f.runs.live_unit_runs().await.expect("live units");
    let owners: Vec<_> = live.into_iter().map(|r| (r.run_id, r.project_id)).collect();
    assert_eq!(
        owners,
        [
            ("mine".to_owned(), None),
            ("theirs".to_owned(), Some(f.project.clone())),
        ]
    );
    assert_eq!(
        f.db.read(crate::schedule_store::pending_projects)
            .await
            .expect("pending"),
        std::slice::from_ref(&f.project)
    );
    f.runs.pending_schedule_notices().await.expect("notices");
}

#[tokio::test]
async fn review_migrated_run_controls_never_follow_a_conflicting_body() {
    use crate::fake_manager_test_support::{FAKE_MANAGER, in_a_fake_manager};
    if !in_a_fake_manager(
        module_path!(),
        "review_migrated_run_controls_never_follow_a_conflicting_body",
    ) {
        return;
    }
    let records = Records::load().await;
    let dir = records.dir.path();
    rusqlite::Connection::open(dir.join("db")).expect("schema five").execute_batch(
        "UPDATE runtime_runs SET body=json_remove(body,'$.run.projectId') WHERE id='run-alpha-web';
         UPDATE runtime_runs SET body=json_set(body,'$.run.unit','foreign.service') WHERE id='run-beta-web';
         UPDATE runtime_runs SET body=json_set(body,'$.run.id','another') WHERE id='run-alpha-build';
         UPDATE runtime_runs SET body=json_remove(body,'$.schedule.project_id') WHERE id='run-scheduled-running-1900006260000';"
    ).expect("damaged rows");
    let db = open(dir, &migrations(MIGRATIONS)).expect("upgrade");
    let hub = Arc::new(Hub::new());
    let projects = Arc::new(ProjectsService::new(
        db.clone(),
        hub.clone(),
        dir.into(),
        vec![],
    ));
    let fixture = crate::personal_run_tests::fixture().await;
    let config = fixture.runs.execution().expect("fixture").clone();
    let runs = RuntimeService::new(db, hub, projects).with_execution(config);
    let manager = std::path::PathBuf::from(std::env::var_os(FAKE_MANAGER).expect("owned"));
    let mut rejected = true;
    for id in [
        "run-alpha-web",
        "run-alpha-build",
        "run-beta-web",
        "run-scheduled-running-1900006260000",
    ] {
        let request = || RunId { run_id: id.into() };
        rejected &= runs.stop(request()).await.is_err();
        rejected &= runs.restart(request()).await.is_err();
    }
    assert!(!manager.join("calls").exists());
    assert!(rejected);
    let visible = runs
        .runs(RunsQuery::default())
        .await
        .expect("history")
        .items;
    assert!(visible.iter().all(|run| run.project_id.is_some()
        && run.id != "another"
        && run.id != "run-scheduled-running-1900006260000"));
}

#[tokio::test]
async fn look_newer_project_cannot_borrow_another_runs_live_unit() {
    let f = crate::personal_run_tests::fixture().await;
    stored_runs(&f).await;
    let unit = launch::unit_name("mine-1", &f.runs.execution().expect("config").paths);
    f.db.write(move |tx|tx.execute(
        "UPDATE runtime_runs SET body=json_set(body,'$.run.unit',?1,'$.run.state','running') WHERE id IN ('mine-1','other')",[unit]
    )).await.expect("two live records");
    let live = f.runs.live_unit_runs().await.expect("live units");
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].run_id, "mine-1");
    assert_eq!(live[0].project_id.as_ref(), Some(&f.project));
}
