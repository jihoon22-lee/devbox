//! A `write` whose path is not plainly a file is never shown as one.

use super::*;

/// Paths omp 19.8.0 takes for a database row, a service, another computer or a file outside the
/// folder, and what "always" widens there. omp keeps an allowance by tool and tier, so one for
/// files reaches no service, and one for a service no file.
const NOT_PLAIN: [(&str, &str); 10] = [
    ("app.db:users:1", KEEP_FILES),
    ("app.db:users:2", KEEP_FILES),
    ("[proc://dev/kill]", KEEP_BEYOND),
    ("ssh://host/etc/hosts", KEEP_BEYOND),
    ("@/abs/at.txt", KEEP_FILES),
    (":/abs/co.txt", KEEP_FILES),
    ("[/abs/br.txt]", KEEP_FILES),
    (r"C:\omp97\win.txt", KEEP_FILES),
    // The settings of omp, and a scheme nobody knows.
    ("cfg://tools", KEEP_ANY),
    ("unknown://x", KEEP_ANY),
];

#[test]
fn a_write_to_a_path_that_is_not_plain_shows_the_input() {
    for (path, keep) in NOT_PLAIN {
        for content in ["", "{\"a\": 1}"] {
            let args = json!({"path": path, "content": content});
            let pretty = serde_json::to_string_pretty(&args).expect("json");
            let card = card_of("write", args);
            let (action, subject, files, reason) = shown(&card);
            assert_eq!(action, PermissionAction::Tool, "{path}");
            assert_eq!(subject, format!("write\n{pretty}"), "{path}");
            assert!(files.is_empty(), "{path}");
            assert_eq!(reason, keep, "{path}");
            assert_eq!((card.complete, &card.answers[..]), (true, &ALL[..]));
        }
    }
}

#[test]
fn a_nested_write_to_such_a_path_says_what_it_widens() {
    for (path, keep) in NOT_PLAIN {
        let mut drive = chat();
        begin(&mut drive, "c", "bash", json!({"command": "run"}));
        let title = format!("Allow tool: write\nPath: {path}\nContent:\nx");
        let mut line = select("u", "c:cmd:1", &title, &options("write"));
        line["parentToolCallId"] = "c".into();
        let step = fed(&mut drive, line);
        let reason = shown(request(&step).1).3.to_owned();
        assert!(reason.ends_with(&format!("\n{keep}")), "{path}: {reason}");
    }
}

#[test]
fn a_write_to_such_a_path_claims_no_file_at_its_start_or_end() {
    for (path, _) in NOT_PLAIN {
        let mut drive = chat();
        let args = json!({"path": path, "content": "x"});
        let mut steps = vec![begin(&mut drive, "c", "write", args)];
        steps.push(end(&mut drive, "c", false, json!({})));
        let bodies: Vec<&ChatItemBody> = steps
            .iter()
            .flat_map(|step| &step.events)
            .filter_map(|event| match event {
                Event::Item(update) => Some(&update.body),
                _ => None,
            })
            .collect();
        assert_eq!(bodies.len(), 2, "{path}: {bodies:?}");
        for body in bodies {
            assert!(
                matches!(body, ChatItemBody::Tool { .. }),
                "{path}: {body:?}"
            );
        }
    }
}

#[test]
fn an_edit_says_what_it_widens() {
    let move_to = |to: &str| json!({"path": "a", "edits": [{"op": "update", "rename": to}]});
    for (args, keep) in [
        (json!({"input": "@@:open a\n@@:find\nq"}), KEEP_FILES),
        (
            json!({"path": "a", "old_string": "x", "new_string": "y"}),
            KEEP_FILES,
        ),
        (move_to("b"), KEEP_FILES),
        (
            json!({"input": "@@:open a\n@@:open ssh://host/b"}),
            KEEP_BEYOND,
        ),
        (
            json!({"path": "[SSH://host/b#1A2B]", "edits": []}),
            KEEP_BEYOND,
        ),
        (move_to("ssh://host/b"), KEEP_BEYOND),
        // Where it goes is said in a way that is not read here, or not at all.
        (
            json!({"input": "*** Begin Patch\n*** Update File: a"}),
            KEEP_ANY,
        ),
        (json!({"path": "a", "edits": "[]"}), KEEP_ANY),
        (json!({"path": 1}), KEEP_ANY),
        (json!({}), KEEP_ANY),
    ] {
        let card = card_of("edit", args.clone());
        assert!(shown(&card).3.ends_with(keep), "{args}: {}", shown(&card).3);
    }
}
