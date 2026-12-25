//! The real `git log` filter over an owned fixture repository, and the titles of stored tasks.
use super::*;
use chrono::{FixedOffset, NaiveDate};
use std::path::Path;

fn day(date: &str) -> Day {
    let date = NaiveDate::parse_from_str(date, "%Y-%m-%d").expect("fixture date");
    let kst = FixedOffset::east_opt(9 * 3600).expect("+09:00");
    Day::new(date, &kst).expect("fixture day")
}

fn git(dir: &Path, args: &[&str], when: Option<&str>) {
    let mut command = std::process::Command::new("git");
    command
        .current_dir(dir)
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", dir);
    if let Some(when) = when {
        command
            .env("GIT_AUTHOR_DATE", when)
            .env("GIT_COMMITTER_DATE", when);
    }
    let status = command.status().expect("run fixture git");
    assert!(status.success(), "git {args:?}");
}
fn commit(dir: &Path, email: &str, subject: &str, when: &str) {
    let author = format!("user.email={email}");
    git(
        dir,
        &[
            "-c",
            &author,
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            subject,
        ],
        Some(when),
    );
}

#[tokio::test]
async fn commits_match_the_exact_email_and_the_calendar_day() {
    let tmp = tempfile::tempdir().expect("owned fixture");
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(&repo).expect("fixture repo");
    git(&repo, &["init", "-q"], None);
    git(&repo, &["config", "user.name", "t"], None);
    git(&repo, &["config", "user.email", "a.b+1@x.io"], None);
    let me = "a.b+1@x.io";
    commit(&repo, me, "yesterday", "2026-10-20T23:59:59+09:00");
    commit(&repo, me, "first", "2026-10-21T00:00:00+09:00");
    commit(
        &repo,
        "aXb+1@x.io",
        "regex lookalike",
        "2026-10-21T10:00:00+09:00",
    );
    commit(
        &repo,
        "za.b+1@x.io",
        "longer address",
        "2026-10-21T11:00:00+09:00",
    );
    commit(&repo, me, "fix x", "2026-10-21T12:00:00+09:00");
    commit(&repo, me, "tomorrow", "2026-10-22T00:00:00+09:00");
    let found = project_commits(&repo, &day("2026-10-21"))
        .await
        .expect("git log");
    let subjects: Vec<String> = found
        .expect("email configured")
        .into_iter()
        .map(|(hash, subject)| {
            assert!(!hash.is_empty() && hash.len() <= 40);
            subject
        })
        .collect();
    assert_eq!(subjects, ["fix x", "first"]);
    // Without an email the project lists nobody's commits.
    git(&repo, &["config", "user.email", ""], None);
    let found = project_commits(&repo, &day("2026-10-21"))
        .await
        .expect("git");
    assert_eq!(found, None);
    let args = log_args(&day("2026-10-21"), me);
    for flag in ["--fixed-strings", "--no-show-signature"] {
        assert!(args.contains(&flag.to_string()), "{flag}");
    }
}

#[tokio::test]
async fn a_stored_value_in_a_title_does_not_reach_the_note() {
    use crate::insert_note_tests::{fixture, lock_secrets};
    use crate::summary::insert_at;
    use devbox_notes::{InsertSummary, NotesError};
    let (_home, mut s) = fixture(&["owned stored value"]).await;
    let now = chrono::Local::now();
    let task = |id: &str, title: &str, state: &str, closed: Option<i64>| {
        serde_json::from_value::<devbox_agents::AgentTask>(serde_json::json!({
            "id": id, "projectId": null, "title": title, "profile": "claude", "baseBranch": null,
            "branch": null, "worktreePath": null, "location": "managed", "workdir": "/owned",
            "sessionId": null, "terminalId": null, "state": state, "reason": null,
            "attention": null, "port": 20000, "prompt": "", "followUps": [], "tokens": null,
            "prUrl": null, "closedHow": null, "createdMs": 0, "updatedMs": 0, "closedMs": closed
        }))
        .expect("fixture task")
    };
    let rows = [
        task("open", "use owned stored value", "idle", None),
        // On the one line it becomes in the note.
        task(
            "done",
            "keep owned  stored value",
            "closed",
            Some(now.timestamp_millis()),
        ),
    ];
    s.db.write(move |tx| {
        rows.iter()
            .try_for_each(|row| devbox_agents::store::put(tx, row))
    })
    .await
    .expect("fixture tasks");
    let ask = InsertSummary { date: None };
    let inserted = insert_at(s.clone(), ask.clone(), now)
        .await
        .expect("insert");
    let file = s.notes.vault().join(&inserted.path);
    let text = std::fs::read_to_string(&file).expect("daily note");
    assert!(
        text.contains(r"[use \[REDACTED\]](devbox:task/open)"),
        "{text}"
    );
    assert!(
        text.contains(r"[keep \[REDACTED\]](devbox:task/done)"),
        "{text}"
    );
    assert!(!text.contains("stored value"), "{text}");
    // Values that cannot be looked for now: nothing is written.
    lock_secrets(&mut s);
    let refused = insert_at(s.clone(), ask, now).await;
    assert!(
        matches!(refused, Err(Fail::Domain(NotesError::SecretsLocked))),
        "{:?}",
        refused.err()
    );
    assert_eq!(std::fs::read_to_string(&file).expect("daily note"), text);
}
