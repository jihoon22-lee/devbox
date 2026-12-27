//! Version 1.1.0 did not link a continuation until someone enabled delegation.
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
        assert_eq!(resume(&f, "first", "b").await, "last");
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
