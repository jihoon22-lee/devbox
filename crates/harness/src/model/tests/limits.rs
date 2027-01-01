use super::{KIB, field, file, option, output, permission, question};
use crate::model::text::middle;
use crate::model::*;

type Make = fn(String) -> ChatItemBody;

#[test]
fn text_over_its_limit_loses_the_middle() {
    let cases: [(Make, usize); 3] = [
        (
            |text| ChatItemBody::Answer {
                text,
                questions: Vec::new(),
            },
            1024 * KIB,
        ),
        (|text| ChatItemBody::Plan { text, steps: None }, 1024 * KIB),
        (
            |text| ChatItemBody::User {
                text,
                instruction: None,
                images: vec![],
            },
            1024 * KIB,
        ),
    ];
    for (make, limit) in cases {
        let mut body = make("a".repeat(limit));
        body.bound();
        assert_eq!(body, make("a".repeat(limit)));
        let mut body = make("a".repeat(limit + 1));
        body.bound();
        let (expected, _) = middle("a".repeat(limit + 1), limit);
        assert_eq!(body, make(expected));
    }
    let (cut, left) = middle("a".repeat(64 * KIB + 1), 64 * KIB);
    assert_eq!(cut.len(), 64 * KIB);
    // The marker takes five bytes of the limit.
    assert_eq!(left, 6);
    assert_eq!(cut.matches("\n…\n").count(), 1);

    let mut body = ChatItemBody::Tool {
        name: "n".repeat(4 * KIB + 1),
        server: None,
        input: "i".repeat(64 * KIB + 1),
        output: output(&"o".repeat(64 * KIB + 1)),
        status: ItemStatus::Done,
    };
    body.bound();
    let ChatItemBody::Tool {
        name,
        input,
        output,
        ..
    } = body
    else {
        panic!("not a tool")
    };
    assert!(name.len() <= 4 * KIB && name.ends_with('…'));
    assert_eq!(input.len(), 64 * KIB);
    assert_eq!((output.text.len(), output.left_out), (64 * KIB, 6));
}

#[test]
fn cutting_keeps_characters_whole() {
    for unit in ["한", "😀", "a한😀"] {
        for limit in [64, 65, 66, 67] {
            let text = unit.repeat(100);
            let (cut, left) = middle(text.clone(), limit);
            assert!(cut.len() <= limit);
            let (head, tail) = cut.split_once("\n…\n").expect("marker");
            assert!(text.starts_with(head) && text.ends_with(tail));
            assert_eq!(left as usize, text.len() - head.len() - tail.len());
        }
    }
    let mut body = ChatItemBody::Notice {
        level: NoticeLevel::Info,
        code: NoticeCode::Tool,
        text: "한".repeat(2000),
    };
    body.bound();
    let ChatItemBody::Notice { text, .. } = body else {
        panic!("not a notice")
    };
    assert!(text.len() <= 4 * KIB && text.ends_with("한…"));
}

#[test]
fn append_keeps_the_head_and_moves_the_tail() {
    for unit in ["x", "한", "😀"] {
        let start = unit.repeat(64 * KIB / unit.len());
        let mut body = ChatItemBody::Command {
            command: "c".into(),
            folder: None,
            output: output(&start),
            exit_code: None,
            status: ItemStatus::Running,
        };
        let mut sent = start.clone();
        let mut head = None;
        for n in 0..50 {
            let chunk = format!("{unit}{n};");
            assert!(body.append(&chunk));
            sent.push_str(&chunk);
            let ChatItemBody::Command { output, .. } = &body else {
                panic!("not a command")
            };
            assert!(output.text.len() <= 64 * KIB);
            let parts: Vec<&str> = output.text.split("\n…\n").collect();
            assert_eq!(parts.len(), 2, "{unit} {n}");
            assert_eq!(
                parts[0],
                head.get_or_insert_with(|| parts[0].to_owned()).as_str()
            );
            assert!(sent.starts_with(parts[0]) && sent.ends_with(parts[1]));
            assert_eq!(
                output.left_out as usize,
                sent.len() - parts[0].len() - parts[1].len()
            );
        }
    }
    let mut thinking = ChatItemBody::Thinking { text: "a".into() };
    assert!(thinking.append("b"));
    assert_eq!(thinking, ChatItemBody::Thinking { text: "ab".into() });
    let mut hidden = ChatItemBody::Hidden { name: "n".into() };
    assert!(!hidden.append("b"));
}

#[test]
fn end_changes_only_the_status() {
    let mut body = ChatItemBody::Compaction {
        status: ItemStatus::Running,
    };
    body.end(ItemStatus::Stopped);
    assert_eq!(
        body,
        ChatItemBody::Compaction {
            status: ItemStatus::Stopped
        }
    );
    let mut body = ChatItemBody::Plan {
        text: "p".into(),
        steps: None,
    };
    body.end(ItemStatus::Failed);
    assert_eq!(
        body,
        ChatItemBody::Plan {
            text: "p".into(),
            steps: None
        }
    );
}

#[test]
fn files_over_their_limits_are_cut_emptied_and_counted() {
    let big = "d".repeat(256 * KIB + 1);
    let mut body = ChatItemBody::Files {
        files: vec![file("a", big)],
        more: 0,
        status: ItemStatus::Done,
    };
    body.bound();
    let ChatItemBody::Files { files, .. } = &body else {
        panic!("not files")
    };
    assert_eq!((files[0].diff.len(), files[0].left_out), (256 * KIB, 6));

    // Four full diffs fill the item; the next file keeps its name only.
    let mut files: Vec<ChatFile> = (0..4).map(|_| file("a", "d".repeat(256 * KIB))).collect();
    files.push(file("e", "d".into()));
    files.extend((0..196).map(|_| file("f", String::new())));
    let mut body = ChatItemBody::Files {
        files,
        more: 1,
        status: ItemStatus::Done,
    };
    body.bound();
    let ChatItemBody::Files { files, more, .. } = &body else {
        panic!("not files")
    };
    assert_eq!((files.len(), *more), (200, 2));
    assert_eq!((files[3].diff.len(), files[3].left_out), (256 * KIB, 0));
    assert_eq!((files[4].diff.as_str(), files[4].left_out), ("", 1));
}

#[test]
fn a_hidden_name_is_a_plain_short_word() {
    let mut body = ChatItemBody::Hidden {
        name: format!("a b\u{1b}한/._-{}", "c".repeat(80)),
    };
    body.bound();
    assert_eq!(
        body,
        ChatItemBody::Hidden {
            name: format!("ab/._-{}", "c".repeat(58))
        }
    );
}

fn bounded(request: ChatRequest) -> ChatRequest {
    let mut body = ChatItemBody::Request(Box::new(request));
    body.bound();
    let ChatItemBody::Request(request) = body else {
        panic!("not a request")
    };
    *request
}

#[test]
fn a_reduced_request_can_only_be_refused() {
    let whole = bounded(permission(vec![file("a", "d".repeat(256 * KIB))]));
    assert_eq!(whole, permission(vec![file("a", "d".repeat(256 * KIB))]));

    let many_files = (0..201).map(|_| file("a", String::new())).collect();
    let cut_before = vec![ChatFile {
        left_out: 1,
        ..file("a", "d".into())
    }];
    let subject = |bytes: usize| {
        let mut request = permission(Vec::new());
        let ChatAsk::Permission { subject, .. } = &mut request.ask else {
            panic!("not a permission")
        };
        *subject = "s".repeat(bytes);
        request
    };
    let mut text = question(Vec::new());
    text.ask = ChatAsk::Question {
        asker: None,
        text: "q".repeat(64 * KIB + 1),
        fields: Vec::new(),
    };
    let fields = (0..51)
        .map(|n| field(&n.to_string(), FieldKind::Text))
        .collect();
    let options = ChatField {
        options: (0..201).map(|n| option(&n.to_string())).collect(),
        ..field("o", FieldKind::One)
    };
    let mut asker = question(Vec::new());
    asker.ask = ChatAsk::Question {
        asker: Some("s".repeat(4 * KIB + 1)),
        text: "q".into(),
        fields: Vec::new(),
    };
    let cases = [
        asker,
        permission(vec![file("a", "d".repeat(256 * KIB + 1))]),
        permission(many_files),
        permission(cut_before),
        subject(64 * KIB + 1),
        text,
        question(fields),
        question(vec![options]),
    ];
    for (n, request) in cases.into_iter().enumerate() {
        let request = bounded(request);
        assert!(!request.complete, "case {n}");
        assert_eq!(request.answers, vec![ChatChoice::Refuse], "case {n}");
    }
    assert!(bounded(subject(64 * KIB)).complete);
}

#[test]
fn a_cut_diff_that_is_then_emptied_counts_only_the_tools_bytes() {
    let mut files: Vec<ChatFile> = (0..4).map(|_| file("a", "d".repeat(256 * KIB))).collect();
    files.push(file("e", "d".repeat(256 * KIB + 1)));
    let mut body = ChatItemBody::Files {
        files,
        more: 0,
        status: ItemStatus::Done,
    };
    body.bound();
    let ChatItemBody::Files { files, .. } = &body else {
        panic!("not files")
    };
    assert_eq!(files[4].diff, "");
    assert_eq!(files[4].left_out as usize, 256 * KIB + 1);
}

#[test]
fn an_answer_with_questions_over_a_limit_keeps_its_text_only() {
    let too_long = ChatField {
        options: vec![option(&"v".repeat(4 * KIB + 1))],
        ..field("a", FieldKind::One)
    };
    let too_many = ChatField {
        options: (0..201).map(|n| option(&n.to_string())).collect(),
        ..field("b", FieldKind::One)
    };
    for bad in [too_long, too_many] {
        let mut body = ChatItemBody::Answer {
            text: "kept".into(),
            questions: vec![field("fine", FieldKind::Text), bad],
        };
        body.bound();
        let expected = ChatItemBody::Answer {
            text: "kept".into(),
            questions: Vec::new(),
        };
        assert_eq!(body, expected);
    }
}

/// Every text with a limit of its own, one byte over it.
#[test]
fn one_byte_over_is_cut_everywhere() {
    let name = "n".repeat(4 * KIB + 1);
    let long = "x".repeat(64 * KIB + 1);
    let size = |mut body: ChatItemBody| {
        body.bound();
        serde_json::to_value(&body).expect("write")
    };
    let len = |value: &serde_json::Value, at: &str| {
        let text = value.pointer(at).and_then(|v| v.as_str());
        text.expect(at).len()
    };

    let thinking = size(ChatItemBody::Thinking {
        text: "t".repeat(1024 * KIB + 1),
    });
    assert_eq!(len(&thinking, "/text"), 1024 * KIB);

    let command = size(ChatItemBody::Command {
        command: long.clone(),
        folder: Some(name.clone()),
        output: output(&long),
        exit_code: None,
        status: ItemStatus::Done,
    });
    assert_eq!(len(&command, "/command"), 64 * KIB);
    assert_eq!(len(&command, "/folder"), 4 * KIB);
    assert_eq!(len(&command, "/output/text"), 64 * KIB);
    assert_eq!(command["output"]["leftOut"], 6);

    let preparation = size(ChatItemBody::Preparation {
        output: output(&long),
        exit_code: None,
        status: ItemStatus::Done,
    });
    assert_eq!(len(&preparation, "/output/text"), 64 * KIB);

    let tool = size(ChatItemBody::Tool {
        name: "n".into(),
        server: Some(name.clone()),
        input: String::new(),
        output: output(""),
        status: ItemStatus::Done,
    });
    assert_eq!(len(&tool, "/server"), 4 * KIB);

    let moved = ChatFile {
        change: ChatFileChange::Move { to: name.clone() },
        ..file(&name, String::new())
    };
    let files = size(ChatItemBody::Files {
        files: vec![moved],
        more: 0,
        status: ItemStatus::Done,
    });
    assert_eq!(len(&files, "/files/0/path"), 4 * KIB);
    assert_eq!(len(&files, "/files/0/change/to"), 4 * KIB);

    let mut asked = permission(Vec::new());
    let ChatAsk::Permission { reason, folder, .. } = &mut asked.ask else {
        panic!("not a permission")
    };
    *reason = Some(long.clone());
    *folder = Some(name.clone());
    let asked = size(ChatItemBody::Request(Box::new(asked)));
    assert_eq!(len(&asked, "/ask/reason"), 64 * KIB);
    assert_eq!(len(&asked, "/ask/folder"), 4 * KIB);
    assert_eq!(asked["complete"], false);

    let described = FieldOption {
        description: Some(name.clone()),
        ..option("v")
    };
    let asked = size(ChatItemBody::Request(Box::new(question(vec![ChatField {
        label: name.clone(),
        options: vec![described],
        preset: vec![long],
        ..field("f", FieldKind::One)
    }]))));
    assert_eq!(len(&asked, "/ask/fields/0/label"), 4 * KIB);
    assert_eq!(len(&asked, "/ask/fields/0/options/0/description"), 4 * KIB);
    assert_eq!(len(&asked, "/ask/fields/0/preset/0"), 64 * KIB);
    assert_eq!(asked["complete"], false);
}

/// Bytes of everything a question's fields carry.
fn asked(fields: &[ChatField]) -> usize {
    fields
        .iter()
        .map(|field| {
            field.name.len()
                + field.label.len()
                + field.preset.iter().map(String::len).sum::<usize>()
                + field
                    .options
                    .iter()
                    .map(|o| {
                        o.value.len()
                            + o.label.len()
                            + o.description.as_ref().map_or(0, String::len)
                    })
                    .sum::<usize>()
        })
        .sum()
}

#[test]
fn the_fields_of_a_question_have_a_total_limit() {
    // Each text is within its own limit; together they are about 120 MiB.
    let large = || ChatField {
        options: (0..200)
            .map(|_| FieldOption {
                description: Some("d".repeat(4 * KIB)),
                ..option(&"v".repeat(4 * KIB))
            })
            .collect(),
        preset: vec!["p".repeat(4 * KIB); 200],
        ..field("f", FieldKind::Many)
    };
    let request = bounded(question((0..50).map(|_| large()).collect()));
    assert!(!request.complete);
    assert_eq!(request.answers, vec![ChatChoice::Refuse]);
    let ChatAsk::Question { fields, .. } = &request.ask else {
        panic!("not a question")
    };
    assert!(asked(fields) <= 256 * KIB, "{}", asked(fields));
    assert!(serde_json::to_vec(&request).expect("write").len() < 512 * KIB);
    let last = fields[0].options.last().expect("option");
    let texts = [
        Some(&last.value),
        Some(&last.label),
        last.description.as_ref(),
    ];
    assert!(texts.iter().flatten().any(|text| text.ends_with('…')));

    // Exactly the limit stays whole, one byte more does not.
    let exact = |more: usize| {
        let mut preset = vec!["p".repeat(64 * KIB); 3];
        // `field` names and labels the field with one byte each.
        preset.push("p".repeat(64 * KIB - 2 + more));
        question(vec![ChatField {
            preset,
            ..field("f", FieldKind::Many)
        }])
    };
    let ChatAsk::Question { fields, .. } = &exact(0).ask else {
        panic!("not a question")
    };
    assert_eq!(asked(fields), 256 * KIB);
    assert!(bounded(exact(0)).complete);
    assert!(!bounded(exact(1)).complete);
}

#[test]
fn a_preparation_takes_appended_output() {
    let mut body = ChatItemBody::Preparation {
        output: output("one\n"),
        exit_code: None,
        status: ItemStatus::Running,
    };
    assert!(body.append("two\n"));
    assert!(body.append(&"x".repeat(64 * KIB)));
    let ChatItemBody::Preparation { output, .. } = body else {
        panic!("not a preparation")
    };
    assert_eq!(output.text.len(), 64 * KIB);
    assert!(output.text.starts_with("one\ntwo\n") && output.left_out > 0);
}
