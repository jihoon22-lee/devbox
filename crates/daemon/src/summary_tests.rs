//! Task 6 "오늘 한 일" composition with injected sources.
use super::*;
use crate::summary_sources::records_of;
use chrono::FixedOffset;
use devbox_runtime::{Run, RunState};
use std::sync::Mutex;

fn kst() -> FixedOffset {
    FixedOffset::east_opt(9 * 3600).expect("+09:00")
}
fn at(text: &str) -> i64 {
    DateTime::parse_from_rfc3339(text)
        .expect("fixture time")
        .timestamp_millis()
}
fn day(date: &str) -> Day {
    Day::new(parse_date(date).expect("fixture date"), &kst()).expect("fixture day")
}
fn task(id: &str, title: &str, how: CloseHow, pr: Option<&str>, closed: &str) -> ClosedTask {
    ClosedTask {
        id: id.into(),
        title: title.into(),
        how: Some(how),
        pr_url: pr.map(Into::into),
        closed_ms: at(closed),
    }
}
fn failure(project: &str, what: Failed, when: &str) -> Failure {
    Failure {
        project_id: (project != "개인").then(|| project.into()),
        project: project.into(),
        what,
        at_ms: at(when),
    }
}

#[derive(Default)]
struct Fake {
    tasks: Vec<ClosedTask>,
    open_tasks: Vec<OpenTask>,
    commits: Commits,
    failures: Vec<Failure>,
    ended: Vec<EndedRun>,
    since_ms: Option<i64>,
    hours: Mutex<Option<u32>>,
}
impl SummarySources for Fake {
    async fn activity_ms(&self, _: &Day) -> R<i64> {
        Ok(0)
    }
    async fn closed_tasks(&self, hours: u32) -> R<Vec<ClosedTask>> {
        *self.hours.lock().expect("hours") = Some(hours);
        Ok(self.tasks.clone())
    }
    async fn open_tasks(&self) -> R<Vec<OpenTask>> {
        Ok(self.open_tasks.clone())
    }
    async fn commits(&self, _: &Day) -> R<Commits> {
        Ok(self.commits.clone())
    }
    async fn records(&self) -> R<Records> {
        Ok(Records {
            failures: self.failures.clone(),
            ended: self.ended.clone(),
            since_ms: self.since_ms,
        })
    }
}

#[tokio::test]
async fn summary_lists_closed_agent_tasks_and_commits_of_the_day() {
    let fake = Fake {
        tasks: vec![
            task(
                "a0",
                "어제 일",
                CloseHow::Merged,
                None,
                "2026-10-20T22:00:00+09:00",
            ),
            task(
                "a1",
                "로그인 고치기",
                CloseHow::PullRequest,
                Some("https://github.com/o/r/pull/7"),
                "2026-10-21T15:00:00+09:00",
            ),
            task(
                "a2",
                "실험",
                CloseHow::Discarded,
                None,
                "2026-10-21T16:00:00+09:00",
            ),
            task(
                "a3",
                "정리한 글",
                CloseHow::Ended,
                None,
                "2026-10-21T17:00:00+09:00",
            ),
        ],
        commits: Commits {
            items: vec![Commit {
                project: "devbox".into(),
                hash: "abc123".into(),
                subject: "fix x".into(),
            }],
            unread: vec!["slow".into()],
        },
        ..Fake::default()
    };
    let now = at("2026-10-21T18:00:00+09:00");
    let out = compose(&fake, &day("2026-10-21"), now)
        .await
        .expect("compose");
    assert!(out.starts_with("### 오늘 한 일\n"), "{out}");
    assert!(out.contains("  - devbox: abc123 fix x\n"), "{out}");
    assert!(
        out.contains("  - [로그인 고치기](devbox:task/a1) · PR · https://github.com/o/r/pull/7\n"),
        "{out}"
    );
    assert!(out.contains("  - [실험](devbox:task/a2) · 폐기\n"), "{out}");
    assert!(
        out.contains("  - [정리한 글](devbox:task/a3) · 끝냄\n"),
        "{out}"
    );
    assert!(
        !out.contains("어제 일"),
        "yesterday's task is left out: {out}"
    );
    assert!(out.contains("slow"), "unread projects are named: {out}");
    let hours = fake.hours.lock().expect("hours").expect("asked");
    assert!(i64::from(hours) * HOUR_MS >= now - day("2026-10-21").start_ms);
}

#[tokio::test]
async fn past_date_summary_uses_that_calendar_day() {
    let d = day("2026-10-19");
    assert_eq!(
        (d.since.as_str(), d.until.as_str()),
        ("2026-10-19 00:00:00 +0900", "2026-10-19 23:59:59 +0900")
    );
    let fake = Fake {
        tasks: vec![
            task(
                "b1",
                "in",
                CloseHow::Merged,
                None,
                "2026-10-19T23:30:00+09:00",
            ),
            task(
                "b2",
                "after",
                CloseHow::Merged,
                None,
                "2026-10-20T00:10:00+09:00",
            ),
            task(
                "b3",
                "before",
                CloseHow::Merged,
                None,
                "2026-10-18T23:50:00+09:00",
            ),
            task(
                "b4",
                "midnight",
                CloseHow::Merged,
                None,
                "2026-10-19T00:00:00+09:00",
            ),
        ],
        ..Fake::default()
    };
    let now = at("2026-10-21T10:00:00+09:00");
    let out = compose(&fake, &d, now).await.expect("compose");
    assert!(out.contains("  - [in](devbox:task/b1) · 병합됨\n"), "{out}");
    assert!(
        out.contains("  - [midnight](devbox:task/b4) · 병합됨\n"),
        "{out}"
    );
    assert!(!out.contains("after") && !out.contains("before"), "{out}");
    // Not "the last 24 hours": the window reaches back to that day's midnight.
    let hours = fake.hours.lock().expect("hours").expect("asked");
    assert!(i64::from(hours) * HOUR_MS >= now - d.start_ms, "{hours}");
}

#[tokio::test]
async fn failed_runs_and_schedules_of_the_day_are_listed_once() {
    let run = |kind, id: &str| Failed::Run {
        kind,
        id: id.into(),
        run_id: format!("r{}", id.len()),
    };
    let schedule = |id: &str| Failed::Schedule {
        id: id.into(),
        run_id: (id == "nightly").then(|| "r11".into()),
    };
    let fake = Fake {
        failures: vec![
            failure(
                "p",
                run(RunKind::Task, "build"),
                "2026-10-21T09:00:00+09:00",
            ),
            failure("p", run(RunKind::Task, "old"), "2026-10-20T09:00:00+09:00"),
            failure(
                "p",
                run(RunKind::Scheduled, "nightly-job"),
                "2026-10-21T03:00:00+09:00",
            ),
            failure("p", schedule("nightly"), "2026-10-21T03:00:00+09:00"),
            failure("q", schedule("hourly"), "2026-10-21T04:00:00+09:00"),
            failure("q", schedule("weekly"), "2026-10-14T04:00:00+09:00"),
        ],
        ..Fake::default()
    };
    let now = at("2026-10-21T18:00:00+09:00");
    let out = compose(&fake, &day("2026-10-21"), now)
        .await
        .expect("compose");
    assert!(
        out.contains("  - p: [build](devbox:run/r5) (작업)\n"),
        "{out}"
    );
    assert!(
        out.contains("  - p: [nightly-job](devbox:run/r11) (예약 실행)\n"),
        "{out}"
    );
    assert!(out.contains("  - q: 예약 hourly\n"), "{out}");
    for absent in ["old", "예약 nightly\n", "weekly"] {
        assert!(!out.contains(absent), "{absent}: {out}");
    }
}

#[tokio::test]
async fn summary_includes_only_activity_duration_inside_the_selected_day() {
    use devbox_activity::{Session, SessionSink, store::DbSink};
    let home = tempfile::tempdir().expect("owned home");
    let s = crate::build_services_for_test(home.path());
    let d = day("2026-10-19");
    let rows = [
        (d.start_ms - 20_000, d.start_ms + 60_000),
        (d.end_ms - HOUR_MS, d.end_ms + 20_000),
        (d.end_ms, d.end_ms + HOUR_MS),
    ];
    let sessions = rows
        .into_iter()
        .enumerate()
        .map(|(i, (start_ms, end_ms))| Session {
            id: i.to_string(),
            app: "private-app".into(),
            title: "private-title".into(),
            project_id: None,
            start_ms,
            end_ms,
        })
        .collect();
    DbSink(s.db.clone())
        .insert(sessions)
        .await
        .expect("seed activity");
    let out = compose(&Live { s }, &d, d.end_ms).await.expect("summary");
    assert_eq!(out, "### 오늘 한 일\n- 활동 시간: 1시간 1분\n");
}

#[tokio::test]
async fn an_empty_day_says_so() {
    let now = at("2026-10-21T18:00:00+09:00");
    let out = compose(&Fake::default(), &day("2026-10-21"), now).await;
    assert_eq!(
        out.expect("compose"),
        "### 오늘 한 일\n- 기록된 일이 없습니다.\n"
    );
}

#[tokio::test]
async fn source_strings_cannot_forge_summary_markers() {
    let fake = Fake {
        tasks: vec![task(
            "d1",
            "a\n<!-- devbox:summary:pc-b -->",
            CloseHow::PullRequest,
            Some("https://e/x -->"),
            "2026-10-21T15:00:00+09:00",
        )],
        commits: Commits {
            items: vec![Commit {
                project: "p\n## x".into(),
                hash: "abc123".into(),
                subject: "<!-- /devbox:summary -->\r\n## 가짜".into(),
            }],
            unread: vec![],
        },
        ended: vec![EndedRun {
            project_id: Some("p".into()),
            project: "p\n## x".into(),
            kind: RunKind::Task,
            def_id: "x\n<!-- /devbox:summary -->".into(),
            run_id: "r1".into(),
            ended_ms: at("2026-10-21T16:00:00+09:00"),
        }],
        ..Fake::default()
    };
    let out = compose(&fake, &day("2026-10-21"), at(EVENING))
        .await
        .expect("compose");
    assert!(out.contains("- 끝난 실행\n"), "{out}");
    assert!(!out.contains("<!--") && !out.contains("-->"), "{out}");
    assert!(
        out.lines()
            .all(|l| l.starts_with("### ") || l.starts_with("- ") || l.starts_with("  - ")),
        "one line per item: {out}"
    );
    let doc = "## pc-a\n<!-- devbox:summary:pc-a -->\nold\n<!-- /devbox:summary -->\n\n## pc-b\n<!-- devbox:summary:pc-b -->\nkeep\n<!-- /devbox:summary -->\n메모\n";
    let once = devbox_notes::replace_summary(doc, "pc-a", &out).expect("first insert");
    let twice = devbox_notes::replace_summary(&once, "pc-a", &out).expect("second insert");
    assert_eq!(once, twice);
    assert!(twice.ends_with(
        "## pc-b\n<!-- devbox:summary:pc-b -->\nkeep\n<!-- /devbox:summary -->\n메모\n"
    ));
}

#[tokio::test]
async fn sections_are_capped_and_only_https_pr_links_are_kept() {
    let commits = (0..105)
        .map(|i| Commit {
            project: "p".into(),
            hash: format!("h{i}"),
            subject: format!("s{i}"),
        })
        .collect();
    let fake = Fake {
        tasks: vec![
            task(
                "c1",
                "js",
                CloseHow::PullRequest,
                Some("javascript:alert(1)"),
                "2026-10-21T15:00:00+09:00",
            ),
            task(
                "c2",
                "plain",
                CloseHow::PullRequest,
                Some("http://e/pr/1"),
                "2026-10-21T15:01:00+09:00",
            ),
            task(
                "c3",
                "ok",
                CloseHow::PullRequest,
                Some("https://e/pr/2"),
                "2026-10-21T15:02:00+09:00",
            ),
        ],
        commits: Commits {
            items: commits,
            unread: vec![],
        },
        ..Fake::default()
    };
    let now = at("2026-10-21T18:00:00+09:00");
    let out = compose(&fake, &day("2026-10-21"), now)
        .await
        .expect("compose");
    assert!(
        out.contains("  - p: h99 s99\n") && !out.contains("h100"),
        "{out}"
    );
    assert!(out.contains("  - 외 5개\n"), "{out}");
    assert!(out.contains("  - [js](devbox:task/c1) · PR\n"), "{out}");
    assert!(out.contains("  - [plain](devbox:task/c2) · PR\n"), "{out}");
    assert!(
        out.contains("  - [ok](devbox:task/c3) · PR · https://e/pr/2\n"),
        "{out}"
    );
    assert!(
        !out.contains("javascript:") && !out.contains("http://"),
        "{out}"
    );
}

#[tokio::test]
async fn summary_lists_open_agent_tasks_only_for_today() {
    let fake = Fake {
        open_tasks: vec![
            OpenTask {
                id: "e1".into(),
                title: "진행 중 작업".into(),
                state: AgentState::Running,
                project: Some("devbox".into()),
                branch: Some("feat/a".into()),
                updated_ms: 20,
            },
            OpenTask {
                id: "e2".into(),
                title: "승인 대기 작업".into(),
                state: AgentState::Waiting,
                project: Some("devbox".into()),
                branch: None,
                updated_ms: 10,
            },
        ],
        ..Fake::default()
    };
    let now = at("2026-10-21T18:00:00+09:00");
    let today = compose(&fake, &day("2026-10-21"), now)
        .await
        .expect("today");
    assert!(today.contains("- 열린 에이전트 작업\n"), "{today}");
    assert!(
        today.contains("  - [승인 대기 작업](devbox:task/e2) · 입력 대기 · devbox\n"),
        "{today}"
    );
    assert!(
        today.contains("  - [진행 중 작업](devbox:task/e1) · 실행 중 · devbox (feat/a)\n"),
        "{today}"
    );
    let waiting_pos = today.find("승인 대기 작업").expect("waiting");
    let running_pos = today.find("진행 중 작업").expect("running");
    assert!(
        waiting_pos < running_pos,
        "waiting precedes running: {today}"
    );

    let past = compose(&fake, &day("2026-10-20"), now).await.expect("past");
    assert!(!past.contains("열린 에이전트 작업"), "{past}");
}

#[tokio::test]
async fn an_open_task_without_a_project_names_only_its_state() {
    let fake = Fake {
        open_tasks: vec![OpenTask {
            id: "f1".into(),
            title: "제목".into(),
            state: AgentState::Running,
            project: None,
            branch: None,
            updated_ms: 1,
        }],
        ..Fake::default()
    };
    let now = at("2026-10-21T18:00:00+09:00");
    let out = compose(&fake, &day("2026-10-21"), now)
        .await
        .expect("today");
    assert!(
        out.contains("  - [제목](devbox:task/f1) · 실행 중\n"),
        "{out}"
    );
}

#[test]
fn only_a_task_with_a_work_folder_is_called_discarded() {
    use devbox_agents::TaskLocation;
    let shown = |location| how(closed_as(Some(CloseHow::Discarded), location));
    assert_eq!(shown(TaskLocation::Worktree), "폐기");
    assert_eq!(shown(TaskLocation::Project), "끝냄");
    let merged = closed_as(Some(CloseHow::Merged), TaskLocation::Project);
    assert_eq!(how(merged), "병합됨");
}

fn run(project: &str, def: &str, id: &str, state: RunState, ended: Option<&str>) -> Run {
    Run {
        id: id.into(),
        project_id: Some(project.into()),
        def_id: def.into(),
        kind: RunKind::Task,
        state,
        exit: None,
        started_ms: at("2026-10-21T01:00:00+09:00") as u64,
        ended_ms: ended.map(|t| at(t) as u64),
        restarts: 0,
        unit: "u".into(),
        ready: false,
        pid: None,
        port: None,
        attempt_id: None,
        graph_fingerprint: None,
        agent_id: None,
        windows: None,
    }
}
const EVENING: &str = "2026-10-21T18:00:00+09:00";
async fn composed(records: Records) -> String {
    let fake = Fake {
        failures: records.failures,
        ended: records.ended,
        since_ms: records.since_ms,
        ..Fake::default()
    };
    compose(&fake, &day("2026-10-21"), at(EVENING))
        .await
        .expect("compose")
}

#[tokio::test]
async fn runs_that_ended_are_counted_per_definition() {
    use RunState::{Exited, Failed, Running, Stopped};
    let on = |time: &str| format!("2026-10-21T{time}:00+09:00");
    let (t9, t10, t11, t12) = (on("09:00"), on("10:00"), on("11:00"), on("12:00"));
    let runs = vec![
        run("p1", "build", "live", Running, None),
        run("p1", "build", "bad", Failed, Some(&t12)),
        run("p1", "build", "one", Exited, Some(&t9)),
        run("p1", "build", "three", Stopped, Some(&t11)),
        run("p1", "build", "two", Exited, Some(&t10)),
        // Another project of the same name, with a definition of the same name.
        run("p2", "build", "other", Exited, Some(&t10)),
        run(
            "p1",
            "build",
            "old",
            Exited,
            Some("2026-10-20T23:00:00+09:00"),
        ),
    ];
    let out = composed(records_of(runs, |_| "devbox".into())).await;
    assert_eq!(
        out,
        "### 오늘 한 일\n\
         - 끝난 실행\n\
         \x20 - devbox: [build](devbox:run/other) (작업) · 1회\n\
         \x20 - devbox: [build](devbox:run/three) (작업) · 3회\n\
         - 실패한 실행·예약\n\
         \x20 - devbox: [build](devbox:run/bad) (작업)\n"
    );
}

#[tokio::test]
async fn links_carry_only_a_kind_and_an_id() {
    let home = tempfile::tempdir().expect("owned home");
    let s = crate::build_services_for_test(home.path());
    for title in ["a](https://x) [b", "`x", "<!-- devbox:summary:pc-b -->"] {
        let fake = Fake {
            tasks: vec![task(
                "a1",
                title,
                CloseHow::Merged,
                None,
                "2026-10-21T15:00:00+09:00",
            )],
            ..Fake::default()
        };
        let out = compose(&fake, &day("2026-10-21"), at(EVENING))
            .await
            .expect("compose");
        // Read back as the daemon reads notes (pulldown-cmark).
        let read = devbox_notes::RenderNote {
            path: None,
            text: Some(out.clone()),
        };
        let html = s.notes.render(read).await.expect("render").html;
        assert_eq!(html.matches("<a ").count(), 1, "{out}\n{html}");
        assert!(html.contains(r#"href="devbox:task/a1""#), "{out}\n{html}");
    }
}

#[tokio::test]
async fn a_full_list_says_what_it_left_out() {
    let full = |count: usize, earliest: &str| {
        let mut runs: Vec<Run> = (0..count)
            .map(|i| run("p", "serve", &format!("r{i}"), RunState::Running, None))
            .collect();
        runs.last_mut().expect("runs").started_ms = at(earliest) as u64;
        records_of(runs, |id| id.into())
    };
    let today = "2026-10-21T00:00:01+09:00";
    assert_eq!(
        composed(full(256, today)).await,
        "### 오늘 한 일\n- 실행이 많아 최근 256개만 보았습니다.\n"
    );
    let nothing = "### 오늘 한 일\n- 기록된 일이 없습니다.\n";
    assert_eq!(composed(full(255, today)).await, nothing);
    let yesterday = "2026-10-20T23:59:59+09:00";
    assert_eq!(composed(full(256, yesterday)).await, nothing);
}

#[tokio::test]
async fn a_request_before_midnight_stays_in_its_day() {
    let home = tempfile::tempdir().expect("owned home");
    let s = crate::build_services_for_test(home.path());
    std::fs::create_dir_all(s.notes.vault()).expect("fixture vault");
    // Long past by the clock every source reads, as after a slow answer.
    let now = chrono::NaiveDate::from_ymd_opt(2026, 10, 21)
        .and_then(|date| date.and_hms_opt(23, 59, 59))
        .and_then(|time| time.and_local_timezone(chrono::Local).earliest())
        .expect("local time");
    let inserted = insert_at(s.clone(), InsertSummary { date: None }, now)
        .await
        .expect("insert");
    let daily = s.notes.vault().join("daily");
    let written: Vec<String> = std::fs::read_dir(&daily)
        .expect("daily folder")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(written, ["2026-10-21.md"]);
    assert_eq!(inserted.path, "daily/2026-10-21.md");
}
#[tokio::test]
async fn the_day_summary_names_personal_failures() {
    let home = tempfile::tempdir().expect("owned home");
    let services = crate::build_services_for_test(home.path());
    let ended = at("2026-10-21T15:00:00+09:00");
    let body = serde_json::json!({"run":{"id":"own","projectId":null,"defId":"backup",
        "kind":"scheduled","state":"failed","exit":null,"startedMs":ended,"endedMs":ended,
        "restarts":0,"unit":"devbox-test-own.service","ready":false,"pid":null,"port":null,
        "attemptId":null},"restart":"no","start_limit":null,"worktree":null,
        "start_limit_notified":false})
    .to_string();
    services
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO runtime_runs(id,owner,project_id,started_ms,body) VALUES('own','personal',NULL,?1,?2)",
                (ended, &body),
            )
        })
        .await
        .expect("recorded run");
    // Its folder is gone at the due time: the schedule fails before it has a run.
    let folder = home.path().canonicalize().expect("owned folder");
    for def in [
        serde_json::json!({"kind":"task","id":"backup","command":"true","cwd":folder}),
        serde_json::json!({"kind":"schedule","id":"daily","task":"backup","cron":"0 15 * * *"}),
        serde_json::json!({"kind":"task","id":"report","command":"true","cwd":folder}),
        serde_json::json!({"kind":"schedule","id":"nightly","task":"report","cron":"0 15 * * *"}),
    ] {
        let request = devbox_runtime::DefineRun {
            expected: None,
            owner: Some(devbox_runtime::RunOwner::Personal),
            project_id: None,
            def: serde_json::from_value(def).expect("definition"),
            save_to: devbox_runtime::SaveTo::ThisPc,
            expect: None,
        };
        services.runs.define(request).await.expect("saved");
    }
    services
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO runtime_schedule_claims(owner,project_id,schedule_id,at_ms,task,result,run_id)
                 VALUES('personal',NULL,'nightly',?1,'report','\"failed\"',NULL),
                       ('personal',NULL,'daily',?1,'backup','\"failed\"','own')",
                [ended],
            )
        })
        .await
        .expect("failed claim");
    let now = at("2026-10-21T18:00:00+09:00");
    let out = compose(&Live { s: services }, &day("2026-10-21"), now)
        .await
        .expect("compose");
    assert!(
        out.contains("  - 개인: [backup](devbox:run/own) (예약 실행)\n"),
        "{out}"
    );
    assert!(!out.contains("예약 daily"), "{out}");
    assert!(out.contains("  - 개인: 예약 nightly\n"), "{out}");
}

#[tokio::test]
async fn a_personal_failure_hides_no_projects_schedule() {
    let when = "2026-10-21T15:00:00+09:00";
    let scheduled = Failed::Run {
        kind: RunKind::Scheduled,
        id: "backup".into(),
        run_id: "own".into(),
    };
    // A project that happens to carry the name the personal runs are listed under.
    let mut project = failure(
        "개인",
        Failed::Schedule {
            id: "nightly".into(),
            run_id: Some("own".into()),
        },
        when,
    );
    project.project_id = Some("p".into());
    let fake = Fake {
        failures: vec![failure("개인", scheduled, when), project],
        ..Fake::default()
    };
    let out = compose(&fake, &day("2026-10-21"), at(when))
        .await
        .expect("compose");
    assert!(out.contains("  - 개인: 예약 nightly\n"), "{out}");
}
