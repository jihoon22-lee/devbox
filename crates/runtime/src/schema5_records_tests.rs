//! Records version 1.0.5 wrote and the answers it gave from them, kept for the upgrade tests.
//! `{ROOT}` stands for the folder above the two projects, `{STAMP}` for a project's approval stamp.
use serde_json::Value;

const RECORDS: &str = include_str!("../tests/fixtures/schema5-records.json");
const ANSWERS: &str = include_str!("../tests/fixtures/schema5-answers.json");

#[test]
fn schema5_fixtures_keep_rows_in_every_table_and_every_answer() {
    let records: Value = serde_json::from_str(RECORDS).expect("records");
    for table in [
        "projects_projects",
        "projects_command_trust",
        "runtime_definitions",
        "runtime_runs",
        "runtime_schedule_state",
        "runtime_schedule_claims",
        "runtime_windows_copies",
        "runtime_windows_readers",
        "runtime_windows_attempts",
    ] {
        let rows = records[table].as_array().expect(table);
        assert!(!rows.is_empty(), "{table}");
        assert!(rows.iter().all(|row| row["rowid"].is_i64()), "{table}");
    }
    for project in records["projects_projects"].as_array().expect("projects") {
        let id = project["id"].as_str().expect("project id");
        assert!(records["files"][id].is_string(), "devbox.toml of {id}");
    }
    let answers: Value = serde_json::from_str(ANSWERS).expect("answers");
    let answers = answers.as_array().expect("calls");
    for method in [
        "runtime.list",
        "runtime.runs",
        "runtime.schedules",
        "runtime.pending_schedule_notices",
    ] {
        assert!(
            answers
                .iter()
                .any(|call| call["method"] == method && call["result"].is_object()),
            "{method}"
        );
    }
}
