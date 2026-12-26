use crate::{Definition, ListRuns, RuntimeError, SaveTo, UndefineRun, service_tests::Fixture};

fn confirmed(project: &str, expected: &Definition) -> UndefineRun {
    serde_json::from_value(serde_json::json!({
        "projectId": project, "id": expected.def.id(), "expected": expected,
    }))
    .expect("deserialize confirmed deletion")
}

async fn expect_stale(f: &Fixture, expected: &Definition) {
    assert!(matches!(
        f.runs.undefine(confirmed(&f.project, expected)).await,
        Err(devbox_protocol::Fail::Domain(
            RuntimeError::DefinitionChanged
        ))
    ));
}

async fn effective(f: &Fixture) -> Definition {
    f.runs
        .list(ListRuns {
            owner: None,
            project_id: Some(f.project.clone()),
            cursor: None,
        })
        .await
        .expect("list definitions")
        .defs
        .remove(0)
}

#[tokio::test]
async fn stale_delete_cannot_remove_a_newly_exposed_definition() {
    let f = Fixture::new().await;
    let local = f.define("web", "echo web", SaveTo::ThisPc).await.definition;
    let project = f
        .define("web", "echo web", SaveTo::Project)
        .await
        .definition;
    f.runs
        .undefine(confirmed(&f.project, &project))
        .await
        .expect("delete project definition");
    expect_stale(&f, &project).await;
    assert_eq!(effective(&f).await, local);
    f.runs
        .undefine(confirmed(&f.project, &local))
        .await
        .expect("confirm local separately");
}

#[tokio::test]
async fn changes_while_confirming_preserve_both_local_and_foreign_edits() {
    let f = Fixture::new().await;
    let first = f
        .define("web", "echo initial", SaveTo::ThisPc)
        .await
        .definition;
    let revised = f
        .define("web", "echo revised", SaveTo::ThisPc)
        .await
        .definition;
    expect_stale(&f, &first).await;
    assert_eq!(effective(&f).await, revised);

    f.write("[[task]]\nid='web'\ncommand='echo external'\n");
    expect_stale(&f, &revised).await;
    let external = effective(&f).await;
    assert_eq!(external.def.command(), Some("echo external"));

    f.write("[[task]]\nid='web'\ncommand='echo new'\n");
    expect_stale(&f, &external).await;
    assert_eq!(effective(&f).await.def.command(), Some("echo new"));
}

#[tokio::test]
async fn create_only_rejects_a_second_writer_in_either_store() {
    for source in [SaveTo::Project, SaveTo::ThisPc] {
        let f = Fixture::new().await;
        let before = f
            .runs
            .list(ListRuns {
                owner: None,
                project_id: Some(f.project.clone()),
                cursor: None,
            })
            .await
            .expect("initial list");
        assert!(before.defs.is_empty());
        let first = f.define("web", "echo first", source).await.definition;
        for destination in [SaveTo::Project, SaveTo::ThisPc] {
            let request = serde_json::from_value(serde_json::json!({
                "projectId": f.project, "saveTo": destination, "expect":"absent",
                "def": {"kind":"task","id":"web","command":"echo second"}
            }))
            .expect("create-only request");
            let err = f.runs.define(request).await.expect_err("definition exists");
            assert!(
                matches!(err, devbox_protocol::Fail::Domain(RuntimeError::DefinitionExists { id }) if id=="web")
            );
            assert_eq!(effective(&f).await, first);
        }
    }
}

#[tokio::test]
async fn editing_requires_the_original_and_never_overwrites_a_shadowed_destination() {
    let f = Fixture::new().await;
    let local = f
        .define("web", "echo local", SaveTo::ThisPc)
        .await
        .definition;
    let file = f
        .define("web", "echo file", SaveTo::Project)
        .await
        .definition;
    let edit = |original: &Definition, save_to| crate::DefineRun {
        expected: None,
        owner: None,
        project_id: Some(f.project.clone()),
        def: local.def.clone(),
        save_to,
        expect: Some(crate::DefineExpectation::Existing(Box::new(
            original.clone(),
        ))),
    };
    for request in [edit(&local, SaveTo::ThisPc), edit(&file, SaveTo::ThisPc)] {
        assert!(matches!(
            f.runs.define(request).await,
            Err(devbox_protocol::Fail::Domain(
                RuntimeError::DefinitionChanged
            ))
        ));
    }
    assert_eq!(effective(&f).await, file);
    f.runs
        .define(edit(&file, SaveTo::Project))
        .await
        .expect("edit the original");
    assert_eq!(effective(&f).await.def, local.def);
}

#[tokio::test]
async fn define_never_ignores_another_owners_write_guard() {
    let f = Fixture::new().await;
    let first = f
        .define("web", "echo first", SaveTo::ThisPc)
        .await
        .definition;
    for request in [
        serde_json::json!({ "projectId": f.project, "expected": first, "saveTo":"thisPc",
            "def": {"kind":"task","id":"web","command":"echo second"} }),
        serde_json::json!({ "owner":{"kind":"personal"}, "expect":"absent", "expected": first,
            "saveTo":"thisPc", "def": first.def }),
    ] {
        assert!(matches!(
            f.runs
                .define(serde_json::from_value(request).expect("write guards"))
                .await,
            Err(devbox_protocol::Fail::Domain(
                RuntimeError::DefinitionChanged
            ))
        ));
    }
    assert_eq!(effective(&f).await, first);
}
