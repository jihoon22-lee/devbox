//! Version 1.1.0 did not link a continuation until someone enabled delegation.
mod origins;
use super::*;
use crate::{delegation::ends, past_tests::moved as terminal};
use rusqlite::Transaction;

async fn history(alter: impl FnOnce(&mut AgentTask)) -> Fixture {
    let f = Fixture::new();
    let first = terminal("first", Some(1), "b");
    let mut middle = terminal("middle", Some(2), "c");
    middle.continues = Some(first.id.clone());
    alter(&mut middle);
    let mut last = talk("last", Some(3));
    last.continues = Some(middle.id.clone());
    for (entry, session) in [(first, "a"), (middle, "b"), (last, "c")] {
        put(&f, entry, had("synthetic", session)).await;
    }
    f
}

fn grant(tx: &Transaction<'_>, task: &str, used: u32) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO agents_lines VALUES (?1,?2)",
        params![task, used],
    )?;
    tx.execute(
        r#"INSERT INTO agents_delegation VALUES (?1,?1,1,0,'{"next":1,"pairs":[],"refused":null}')"#,
        [task],
    )?;
    Ok(())
}

fn remove(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<()> {
    let item = store::get(tx, id)?.expect("surviving entry");
    ends::forget(tx, id)?;
    store::delete(tx, id, &item, 5)
}

async fn resume(f: &Fixture, from: &str, session: &str) -> String {
    let mut next = talk("again", None);
    next.continues = Some(from.to_owned());
    put(f, next.clone(), had("synthetic", session)).await;
    f.svc
        .db
        .write(move |tx| {
            ends::start(tx, &mut next, None)?.expect("continue");
            let link = delegation(tx, &next.id)?.expect("counter");
            assert!(!link.enabled && link.stored.pairs.is_empty());
            Ok(link.line)
        })
        .await
        .expect("write")
        .0
}

#[tokio::test]
async fn a_legacy_line_survives_selection_and_deletion_in_either_order() {
    for deleted in [
        vec![],
        vec!["middle"],
        vec!["middle", "last"],
        vec!["last", "middle"],
    ] {
        let f = history(|_| {}).await;
        f.svc
            .db
            .write(move |tx| {
                grant(tx, "last", 3)?;
                for id in deleted {
                    remove(tx, id)?;
                }
                Ok(())
            })
            .await
            .expect("delete");
        assert_spent_on_resume(&f).await;
    }
}

#[tokio::test]
async fn a_terminal_keeps_the_spent_line_when_v110_already_deleted_the_middle_entry() {
    let f = Fixture::new();
    let first = terminal("first", Some(1), "b");
    let mut middle = talk("middle", Some(2));
    middle.continues = Some(first.id.clone());
    let mut last = talk("last", Some(3));
    last.continues = Some(middle.id.clone());
    for (entry, session) in [(first, "a"), (middle.clone(), "b"), (last, "b")] {
        put(&f, entry, had("synthetic", session)).await;
    }
    f.svc
        .db
        .write(move |tx| {
            grant(tx, "last", 3)?;
            // v1.1.0 removed the edge without linking the ungranted predecessor.
            tx.execute(
                "UPDATE agents_tasks SET body=json_remove(body,'$.continues') WHERE id='last'",
                [],
            )?;
            store::delete(tx, "middle", &middle, 4)?;
            remove(tx, "last")
        })
        .await
        .expect("delete the last grant after upgrading");
    assert_spent_on_resume(&f).await;
}

async fn assert_spent_on_resume(f: &Fixture) {
    assert_eq!(resume(f, "first", "b").await, "last");
    let saved = f
        .again()
        .delegation(GetAgent { id: "again".into() })
        .await
        .expect("read after restart");
    assert_eq!(
        (saved.used, saved.enabled, saved.pairs.len()),
        (3, false, 0)
    );
}

// The surviving entries precede two more chats in b. Only the last one
// spent starts. The old version then erased its immediate predecessor.
async fn severed(entries: &[(&str, &str, &str)]) -> Fixture {
    let f = Fixture::new();
    let mut previous = None;
    for (index, (id, initial, current)) in entries
        .iter()
        .copied()
        .chain([("gap", "b", "b"), ("last", "b", "b")])
        .enumerate()
    {
        let time = Some(index as i64 + 1);
        let mut task = if initial == current {
            talk(id, time)
        } else {
            terminal(id, time, current)
        };
        task.continues = previous;
        previous = Some(task.id.clone());
        put(&f, task, had("synthetic", initial)).await;
    }
    f.svc
        .db
        .write(|tx| {
            grant(tx, "last", 3)?;
            let gap = store::get(tx, "gap")?.expect("old predecessor");
            tx.execute(
                "UPDATE agents_tasks SET body=json_remove(body,'$.continues') WHERE id='last'",
                [],
            )?;
            store::delete(tx, "gap", &gap, 10)
        })
        .await
        .expect("v1.1.0 deletion");
    f
}

#[tokio::test]
async fn severed_walk_finds_the_grant_before_any_deletion() {
    let f = severed(&[("earlier", "a", "a"), ("first", "a", "b")]).await;
    assert_eq!(resume(&f, "earlier", "a").await, "last");
    assert_eq!(count(&f, "SELECT count(*) FROM agents_lines").await, 1);
}

#[tokio::test]
async fn severed_walk_survives_deleting_the_terminal_before_the_grant() {
    let f = severed(&[("earlier", "a", "a"), ("first", "a", "b")]).await;
    f.svc
        .db
        .write(|tx| {
            remove(tx, "first")?;
            remove(tx, "last")
        })
        .await
        .expect("delete the terminal first");
    assert_eq!(resume(&f, "earlier", "a").await, "last");
}

fn temporary_line(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    grant(tx, "earlier", 0)?;
    tx.execute(
        "UPDATE agents_delegation SET version=0 WHERE parent='earlier'",
        [],
    )?;
    tx.execute(
        "INSERT INTO agents_delegation SELECT 'first',line,version,enabled,body
         FROM agents_delegation WHERE parent='earlier'",
        [],
    )?;
    Ok(())
}

#[tokio::test]
async fn severed_walk_searches_past_an_existing_temporary_line() {
    for delete in [false, true] {
        let f = severed(&[("earlier", "a", "a"), ("first", "a", "b")]).await;
        f.svc
            .db
            .write(move |tx| {
                temporary_line(tx)?;
                if delete {
                    remove(tx, "first")?;
                    remove(tx, "last")?;
                }
                Ok(())
            })
            .await
            .expect("staged dormant links");
        assert_eq!(resume(&f, "earlier", "a").await, "last");
        assert_eq!(count(&f, "SELECT count(*) FROM agents_lines").await, 1);
    }
}

#[tokio::test]
async fn severed_walk_follows_two_switches_across_two_gaps_in_either_order() {
    for deleted in [
        vec![],
        vec!["first", "second", "last"],
        vec!["second", "last", "first"],
        vec!["last", "second", "first"],
    ] {
        let f = severed(&[
            ("earlier", "a", "a"),
            ("first", "a", "x"),
            ("old-gap", "x", "x"),
            ("second", "x", "b"),
        ])
        .await;
        f.svc
            .db
            .write(move |tx| {
                let gap = store::get(tx, "old-gap")?.expect("older gap");
                tx.execute(
                    "UPDATE agents_tasks SET body=json_remove(body,'$.continues') WHERE id='second'",
                    [],
                )?;
                store::delete(tx, "old-gap", &gap, 11)?;
                for id in deleted {
                    remove(tx, id)?;
                }
                Ok(())
            })
            .await
            .expect("delete across two switches");
        assert_eq!(resume(&f, "earlier", "a").await, "last");
        assert_eq!(count(&f, "SELECT used FROM agents_lines").await, 3);
    }
}

#[tokio::test]
async fn severed_walk_refuses_conflicts_before_reopening_or_unlinking() {
    let f = severed(&[("earlier", "a", "a"), ("first", "a", "b")]).await;
    let mut next = talk("again", None);
    next.continues = Some("earlier".into());
    put(&f, next.clone(), had("synthetic", "a")).await;
    f.svc
        .db
        .write(move |tx| {
            grant(tx, "earlier", 2)?;
            assert!(matches!(
                ends::start(tx, &mut next, None)?,
                Err(AgentsError::PastUnavailable { .. })
            ));
            assert!(delegation(tx, "again")?.is_none());
            Ok(())
        })
        .await
        .expect("reject ambiguous resume");
    assert!(f.svc.db.write(|tx| remove(tx, "first")).await.is_err());
    assert_eq!(count(&f, "SELECT sum(used) FROM agents_lines").await, 5);
    assert_eq!(count(&f, "SELECT count(*) FROM agents_delegation").await, 2);
}

#[tokio::test]
async fn severed_history_keeps_every_match_after_the_terminal_is_deleted() {
    let f = severed(&[("first", "a", "b"), ("second", "b", "b")]).await;
    f.svc
        .db
        .write(|tx| {
            remove(tx, "last")?;
            remove(tx, "first")
        })
        .await
        .expect("delete the grant and terminal");
    assert_eq!(resume(&f, "second", "b").await, "last");
    assert_eq!(count(&f, "SELECT used FROM agents_lines").await, 3);
}

#[tokio::test]
async fn severed_history_reaches_the_terminals_unlinked_predecessor() {
    let f = severed(&[("earlier", "a", "a"), ("first", "a", "b")]).await;
    f.svc
        .db
        .write(|tx| {
            remove(tx, "last")?;
            let earlier = delegation(tx, "earlier")?.expect("linked through the terminal");
            assert_eq!(earlier.line, "last");
            assert!(!earlier.enabled && earlier.stored.pairs.is_empty());
            Ok(())
        })
        .await
        .expect("recover the earlier session");
}

#[tokio::test]
async fn severed_history_replaces_the_entire_unspent_pre_grant_line() {
    let f = severed(&[("earlier", "a", "a"), ("first", "a", "b")]).await;
    f.svc
        .db
        .write(|tx| {
            // Older repairs could leave this line behind. New deletions
            // check for a spent counter before creating an empty one.
            temporary_line(tx)?;
            let dormant = delegation(tx, "first")?.expect("pre-grant line");
            assert_eq!(dormant.version, 0);
            assert_eq!(
                delegation(tx, "earlier")?.expect("earlier").line,
                dormant.line
            );
            remove(tx, "last")?;
            Ok(())
        })
        .await
        .expect("replace the temporary line");
    assert_spent_on_resume(&f).await;
    assert_eq!(count(&f, "SELECT count(*) FROM agents_lines").await, 1);
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM agents_delegation WHERE line='last' AND enabled=0"
        )
        .await,
        3
    );
}

#[tokio::test]
async fn severed_walk_checks_for_a_spent_line_before_creating_a_temporary_one() {
    let f = severed(&[
        ("oldest", "a", "a"),
        ("earlier", "a", "a"),
        ("first", "a", "b"),
    ])
    .await;
    f.svc
        .db
        .write(|tx| {
            remove(tx, "oldest")?;
            for id in ["earlier", "first"] {
                let saved = delegation(tx, id)?.expect("verified line");
                assert_eq!(saved.line, "last");
                assert!(!saved.enabled && saved.stored.pairs.is_empty());
            }
            remove(tx, "last")
        })
        .await
        .expect("delete the oldest and the grant");
    assert_spent_on_resume(&f).await;
    assert_eq!(count(&f, "SELECT count(*) FROM agents_lines").await, 1);
}

#[tokio::test]
async fn severed_history_never_discards_a_conflicting_spent_line() {
    for owner in ["first", "second"] {
        let f = severed(&[("first", "a", "b"), ("second", "b", "b")]).await;
        f.svc
            .db
            .write(move |tx| grant(tx, owner, 2))
            .await
            .expect("other grant");
        assert!(f.svc.db.write(|tx| remove(tx, "last")).await.is_err());
        f.svc
            .db
            .read(move |tx| {
                assert!(store::get(tx, "last")?.is_some());
                assert_eq!(delegation(tx, owner)?.expect("other line").line, owner);
                assert_eq!(delegation(tx, "last")?.expect("last line").line, "last");
                Ok(())
            })
            .await
            .expect("rolled back");
        assert_eq!(count(&f, "SELECT count(*) FROM agents_delegation").await, 2);
        assert_eq!(count(&f, "SELECT sum(used) FROM agents_lines").await, 5);
    }
}

#[tokio::test]
async fn a_terminal_session_alone_cannot_keep_a_spent_line() {
    let prior = r#"{"id":"b","file":"/owned/work/prior.jsonl","folder":"/owned/work"}"#;
    let other = r#"{"id":"b","file":"/owned/work/other.jsonl","folder":"/owned/work"}"#;
    for (tool, initial, granted) in [
        ("synthetic", "", "b"),
        ("pi", prior, other),
        ("omp", prior, other),
    ] {
        let f = Fixture::new();
        let first = terminal("first", Some(1), "b");
        let mut record = had(tool, initial).expect("terminal");
        if initial.is_empty() {
            record.conversation = None;
        }
        put(&f, first, Some(record)).await;
        put(&f, talk("last", Some(3)), had(tool, granted)).await;
        f.svc
            .db
            .write(|tx| {
                grant(tx, "last", 3)?;
                remove(tx, "last")
            })
            .await
            .expect("delete");
        assert_eq!(count(&f, "SELECT count(*) FROM agents_lines").await, 0);
    }
}

#[tokio::test]
async fn resuming_an_ungranted_branch_keeps_its_siblings_when_the_fork_is_deleted() {
    let f = history(|_| {}).await;
    let line = resume(&f, "first", "b").await;
    f.svc
        .db
        .write(move |tx| {
            tx.execute("UPDATE agents_lines SET used=3 WHERE line=?1", [&line])?;
            tx.execute(
                "UPDATE agents_delegation SET version=1 WHERE parent='again'",
                [],
            )?;
            remove(tx, "first")?;
            for survivor in ["middle", "last"] {
                let kept =
                    delegation(tx, survivor)?.expect("sibling linked before deleting the fork");
                assert_eq!(kept.line, line);
                assert!(!kept.enabled && kept.stored.pairs.is_empty());
            }
            Ok(())
        })
        .await
        .expect("retain pre-grant siblings");
}

#[tokio::test]
async fn deleting_the_oldest_entry_preserves_later_links_before_the_first_grant() {
    let f = history(|_| {}).await;
    f.svc
        .db
        .write(|tx| {
            remove(tx, "first")?;
            let middle = delegation(tx, "middle")?.expect("middle link");
            let last = delegation(tx, "last")?.expect("last link");
            assert_eq!(middle.line, last.line);
            assert_eq!((middle.version, last.version), (0, 0));
            assert!(!middle.enabled && !last.enabled);
            tx.execute("UPDATE agents_lines SET used=3 WHERE line=?1", [&last.line])?;
            tx.execute(
                "UPDATE agents_delegation SET version=1 WHERE parent='last'",
                [],
            )?;
            remove(tx, "last")?;
            Ok(())
        })
        .await
        .expect("retain dormant line");
    resume(&f, "middle", "c").await;
    assert_eq!(count(&f, "SELECT used FROM agents_lines").await, 3);
}

#[tokio::test]
async fn an_unverified_middle_entry_never_bridges_two_sessions() {
    for change in [
        (|t: &mut AgentTask| t.session_id = Some("other".into())) as fn(&mut AgentTask),
        |t| t.workdir = "/other".into(),
        |t| t.project_id = Some("other".into()),
        |t| t.profile = "other".into(),
        |t| t.delegated_by = Some("other".into()),
        |t| t.imported = true,
    ] {
        let f = history(change).await;
        f.svc
            .db
            .write(|tx| grant(tx, "last", 3))
            .await
            .expect("grant");
        assert_ne!(resume(&f, "first", "b").await, "last");
        f.svc
            .db
            .write(|tx| remove(tx, "last"))
            .await
            .expect("delete");
        assert_eq!(
            count(&f, "SELECT count(*) FROM agents_lines WHERE line='last'").await,
            0
        );
    }
}

#[tokio::test]
async fn conflicting_legacy_lines_never_merge_or_lose_their_bridge() {
    let f = history(|_| {}).await;
    let mut next = talk("again", None);
    next.continues = Some("middle".into());
    put(&f, next.clone(), had("synthetic", "c")).await;
    f.svc
        .db
        .write(move |tx| {
            grant(tx, "first", 2)?;
            grant(tx, "last", 3)?;
            assert!(matches!(
                ends::start(tx, &mut next, None)?,
                Err(AgentsError::PastUnavailable { .. })
            ));
            assert!(delegation(tx, "middle")?.is_none());
            assert!(delegation(tx, "again")?.is_none());
            Ok(())
        })
        .await
        .expect("reject conflicting history");
    assert!(f.svc.db.write(|tx| remove(tx, "middle")).await.is_err());
    f.svc
        .db
        .read(|tx| {
            let last = store::get(tx, "last")?.expect("last");
            assert_eq!(last.continues.as_deref(), Some("middle"));
            assert!(store::get(tx, "middle")?.is_some());
            assert_eq!(delegation(tx, "first")?.expect("first").line, "first");
            assert_eq!(delegation(tx, "last")?.expect("last").line, "last");
            Ok(())
        })
        .await
        .expect("rolled back");
}
