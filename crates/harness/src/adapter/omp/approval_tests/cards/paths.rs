//! A `write` whose path is not plainly a file is never shown as one.

use super::*;

/// Paths omp 19.8.0 takes for a database row, a service or a file outside the folder.
const NOT_PLAIN: [&str; 7] = [
    "app.db:users:1",
    "app.db:users:2",
    "[proc://dev/kill]",
    "@/abs/at.txt",
    ":/abs/co.txt",
    "[/abs/br.txt]",
    r"C:\omp97\win.txt",
];

#[test]
fn a_write_to_a_path_that_is_not_plain_shows_the_input() {
    for path in NOT_PLAIN {
        for content in ["", "{\"a\": 1}"] {
            let args = json!({"path": path, "content": content});
            let pretty = serde_json::to_string_pretty(&args).expect("json");
            let card = card_of("write", args);
            let (action, subject, files, reason) = shown(&card);
            assert_eq!(action, PermissionAction::Tool, "{path}");
            assert_eq!(subject, format!("write\n{pretty}"), "{path}");
            assert!(files.is_empty(), "{path}");
            assert_eq!(reason, KEEP_SERVICE, "{path}");
            assert_eq!((card.complete, &card.answers[..]), (true, &ALL[..]));
        }
    }
}

#[test]
fn a_nested_write_to_such_a_path_does_not_speak_of_files() {
    for path in NOT_PLAIN {
        let mut drive = chat();
        begin(&mut drive, "c", "bash", json!({"command": "run"}));
        let title = format!("Allow tool: write\nPath: {path}\nContent:\nx");
        let mut line = select("u", "c:cmd:1", &title, &options("write"));
        line["parentToolCallId"] = "c".into();
        let step = fed(&mut drive, line);
        let reason = shown(request(&step).1).3.to_owned();
        assert!(reason.ends_with(KEEP_SERVICE), "{path}: {reason}");
        assert!(!reason.contains(KEEP_FILES), "{path}: {reason}");
    }
}

#[test]
fn a_write_to_such_a_path_claims_no_file_at_its_start_or_end() {
    for path in NOT_PLAIN {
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
