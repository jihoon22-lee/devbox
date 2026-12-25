//! What the screen showed is compared with the files: the definition, the row, the value.
use super::*;

#[tokio::test]
async fn what_was_shown_must_still_be_there() -> T {
    let same = row("ops/s", "s: todo\n");
    let n = fixture(&[
        ("db.md", &ops()),
        ("r.md", ROW),
        ("same-1.md", &same),
        ("same-2.md", &same),
        ("bad.md", &row("ops/a b", "s: todo\n")),
        ("templates/t.md", &row("ops/t", "s: todo\n")),
    ])
    .await;
    let database = shown(&n).await;
    let done = || set("s", text("todo"), text("done"));
    let r = |p: &str, row: &str| request(&database, p, Some(row), done());

    // The definition: other views do not matter, everything else does.
    let definition = changed(ChangedPart::Definition, None);
    let gone = std::fs::read_to_string(n.vault().join("db.md"))?;
    for text in [
        "# 점검\n".to_owned(),
        ops()
            .replace("\"key\":\"memo\"", "\"key\":\"note\"")
            .replace(",\"memo\"]", "]"),
        ops().replace("\"name\":\"메모\"", "\"name\":\"비고\""),
        ops().replace(",{\"value\":\"c\",\"name\":\"C\"}", ""),
        ops().replace("\"id\":\"ops\"", "\"id\":\"other\""),
        ops().replace("\"version\":1", "\"version\":2"),
    ] {
        assert_ne!(text, gone);
        n.write("db.md", text);
        assert_eq!(domain(send(&n, r("r.md", "r1")).await), definition);
    }
    std::fs::remove_file(n.vault().join("db.md"))?;
    assert_eq!(domain(send(&n, r("r.md", "r1")).await), definition);
    n.write("db.md", ops());
    n.write("copy/db.md", ops());
    let refresh = |paths: &[&str]| {
        n.svc
            .refresh(paths.iter().map(|p| (*p).to_owned()).collect())
    };
    refresh(&["db.md", "copy/db.md"])
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        domain(send(&n, r("r.md", "r1")).await),
        definition,
        "two pages"
    );
    std::fs::remove_file(n.vault().join("copy/db.md"))?;
    refresh(&["copy/db.md"])
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(n.read("r.md"), ROW);
    n.write(
        "db.md",
        ops().replace("\"value\":\"doing\"}]", "\"value\":\"todo\"}]"),
    );
    assert!(send(&n, r("r.md", "r1")).await.is_ok(), "another filter");

    // The row, as its file is now.
    let moved = changed(ChangedPart::Row, None);
    for text in [
        ROW.replace("ops/r1", "other/r1"),
        ROW.replace("ops/r1", "ops/r2"),
        ROW.replace("ops/r1", "ops/"),
        ROW.replace("ops/r1", "[ops/r1]"),
        ROW.replace("devbox-row: ops/r1\n", ""),
        "본문\n".into(),
    ] {
        n.write("r.md", &text);
        assert_eq!(domain(send(&n, r("r.md", "r1")).await), moved, "{text}");
        assert_eq!(n.read("r.md"), text);
    }
    std::fs::rename(n.vault().join("r.md"), n.vault().join("moved.md"))?;
    for (path, row) in [
        ("r.md", "r1"),
        ("no/folder.md", "r1"),
        ("templates/t.md", "t"),
    ] {
        assert_eq!(domain(send(&n, r(path, row)).await), moved, "{path}");
    }
    assert!(!n.vault().join("r.md").exists() && !n.vault().join("no").exists());
    let hidden = domain(send(&n, r(".trash/r.md", "r1")).await);
    assert_eq!(hidden, NotesError::OutOfVault);

    // Notes that share the ID, and an ID that is none.
    let paths = vec!["same-1.md".to_owned(), "same-2.md".to_owned()];
    let problem = RowProblem::SameId { paths };
    let shared = domain(send(&n, r("same-1.md", "s")).await);
    assert_eq!(shared, NotesError::RowProblem { problem });
    let bad = domain(
        send(
            &n,
            UpdateRow {
                rev: Some(n.file_rev("bad.md")),
                ..request(&database, "bad.md", None, done())
            },
        )
        .await,
    );
    let problem = RowProblem::BadRowId;
    assert_eq!(bad, NotesError::RowProblem { problem });
    assert_eq!(n.read("bad.md"), row("ops/a b", "s: todo\n"));

    // The front matter.
    let twice = FrontProblem::Twice {
        key: "x".into(),
        first: 4,
        second: 5,
    };
    let large = format!("x: {}\n", "y".repeat(64 * 1024));
    let memo = || set("memo", None, text("a"));
    for (text, change, problem) in [
        (
            row("ops/r1", "s: todo\n").replace("\n---\n", "\n"),
            done(),
            FrontProblem::Open,
        ),
        (row("ops/r1", &large), done(), FrontProblem::TooLarge),
        (row("ops/r1", "s: todo\nx: 1\nx: 2\n"), done(), twice),
        (
            row("ops/r1", "s: {a: 1}\n"),
            done(),
            FrontProblem::Unread { line: 3 },
        ),
        // No value to see, but not empty either.
        (
            row("ops/r1", "s: {a: 1}\n"),
            set("s", None, None),
            FrontProblem::Unread { line: 3 },
        ),
        (
            row("ops/r1", "s: todo\n...\n"),
            memo(),
            FrontProblem::NotProperties { line: 4 },
        ),
        (
            row("ops/r1", "s: todo\nx:\n  - b: [1\n"),
            memo(),
            FrontProblem::NotProperties { line: 4 },
        ),
    ] {
        n.write("r.md", &text);
        let refused = send(&n, request(&database, "r.md", Some("r1"), change)).await;
        assert_eq!(domain(refused), front(problem));
        assert_eq!(n.read("r.md"), text);
    }
    Ok(())
}

#[tokio::test]
async fn a_quoted_or_reordered_value_is_the_same_value() -> T {
    let n = fixture(&[("db.md", &ops())]).await;
    // Written otherwise than shown: it is what was shown.
    for (rest, key, was, value, after) in [
        (
            "s: \"todo\"\n",
            "s",
            text("todo"),
            text("done"),
            "s: done\n",
        ),
        (
            "m: [b, a, b]\n",
            "m",
            list(&["a", "b"]),
            list(&["a"]),
            "m: [a]\n",
        ),
        (
            "m: a\n",
            "m",
            list(&["a"]),
            list(&["a", "b"]),
            "m: [a, b]\n",
        ),
        ("memo: \"\"\n", "memo", None, text("가"), "memo: 가\n"),
        ("memo: ''\n", "memo", None, text("가"), "memo: 가\n"),
        ("m: []\n", "m", None, list(&["a"]), "m: [a]\n"),
        ("m: [null]\n", "m", None, list(&["a"]), "m: [null, a]\n"),
    ] {
        n.write("r.md", row("ops/r1", rest));
        let answer = change(&n, set(key, was, value.clone())).await;
        assert_eq!(answer.expect(rest), updated("r1", value));
        assert_eq!(n.read("r.md"), row("ops/r1", after));
    }
    // Already what is wanted: nothing is written, whatever was shown.
    for (rest, key, value, now) in [
        ("s: 'done'\n", "s", text("done"), text("done")),
        ("m: [a, b, a]\n", "m", list(&["b", "a"]), list(&["a", "b"])),
        ("m: a\n", "m", list(&["a"]), list(&["a"])),
        ("m: [a]\n", "m", text("a"), list(&["a"])),
        ("memo: \"\"\n", "memo", None, None),
        ("memo: ''\n", "memo", text(""), None),
        ("m: []\n", "m", None, None),
        ("m: [null]\n", "m", list(&[]), None),
        ("", "m", None, None),
    ] {
        n.write("r.md", row("ops/r1", rest));
        let file = n.identity("r.md");
        let answer = change(&n, set(key, text("doing"), value)).await;
        assert_eq!(answer.expect(rest), updated("r1", now.clone()), "{rest}");
        assert_eq!(n.identity("r.md"), file, "{rest}");
        assert_eq!(seen(&n, "r.md", key).await, now, "{rest} in the index");
    }

    // A long value is shown cut: the part that is shown is neither all of it nor
    // what may be written over.
    let (long, part) = ("가".repeat(1500), "가".repeat(200));
    let note = row("ops/r1", &format!("memo: {long}\n"));
    n.write("r.md", &note);
    let line = 3;
    // Whatever was shown: its start must not be told as the value that is there now.
    for (was, value) in [
        (text(&part), text(&part)),
        (text(&part), text("a")),
        (text(&part), None),
        (text("b"), text("a")),
        (None, text("a")),
    ] {
        let refused = change(&n, set("memo", was, value)).await;
        assert_eq!(domain(refused), front(FrontProblem::Unread { line }));
    }
    assert_eq!(n.read("r.md"), note);
    Ok(())
}
