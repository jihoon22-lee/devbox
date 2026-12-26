//! The forms of `ask` and of extensions, as recorded and made up.

mod answers;

use super::open_tests::{Drive, written};
use super::turn_tests::read::{chat, command, fed, recorded};
use crate::adapter::rpc::replay::{Play, Replay, replay};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

fn form(html: &str) -> Value {
    json!({"type": "extension_ui_request", "id": "u", "method": "form", "html": html})
}

fn request_of(events: &[Event]) -> &ChatRequest {
    events
        .iter()
        .find_map(|event| match event {
            Event::Item(update) => match &update.body {
                ChatItemBody::Request(request) => Some(request),
                _ => None,
            },
            _ => None,
        })
        .expect("a request")
}

fn asked(line: Value) -> (Drive, ChatRequest) {
    let mut drive = chat();
    let step = fed(&mut drive, line);
    let card = request_of(&step.events).clone();
    (drive, card)
}

fn read(card: &ChatRequest) -> (&str, &[ChatField]) {
    match &card.ask {
        ChatAsk::Question { text, fields, .. } => (text, fields),
        other => panic!("{other:?}"),
    }
}

/// `name: Kind "label" [value label, …] =preset other secret lines`
fn field(field: &ChatField) -> String {
    let mut line = format!("{}: {:?} {:?}", field.name, field.kind, field.label);
    let options: Vec<String> = field
        .options
        .iter()
        .map(|o| format!("{} {:?}", o.value, o.label))
        .collect();
    if !options.is_empty() {
        line += &format!(" [{}]", options.join(", "));
    }
    for preset in &field.preset {
        line += &format!(" ={preset}");
    }
    if field.other {
        line += " other";
    }
    if field.secret {
        line += " secret";
    }
    if field.multiline {
        line += " lines";
    }
    assert!(!field.required);
    line
}

fn fields(card: &ChatRequest) -> Vec<String> {
    read(card).1.iter().map(field).collect()
}

#[test]
fn html_becomes_fields() {
    let long = "q".repeat(1025);
    let long_html = format!("<p>{long}</p><input name=a>");
    let table: &[(&str, &str, &[&str])] = &[
        (
            "<p>Long question?</p><label>Short <input name=a></label><p>Tail</p>",
            "Long question?\nTail",
            &["a: Text \"Short\""],
        ),
        (
            "<p>Which port?</p><input name=port type=number min=1 max=9 value=3><p>When?</p><div><input name=d type=date value=soon></div>",
            "",
            &["port: Number \"Which port? (1~9)\" =3", "d: Date \"When?\""],
        ),
        (
            "<label for=p>Key</label><input id=p name=key type=password><input id=q type=checkbox name=quick><label for=q>Quick</label>",
            "omp가 비밀번호 칸에 적은 답을 모델에 보냅니다.",
            &[
                "key: Text \"Key\" secret",
                "quick: Many \"Quick\" [on \"예\"]",
            ],
        ),
        (
            "<fieldset><legend>Net</legend><p>Port?</p><input name=port><input name=host></fieldset><fieldset><legend>Size</legend><label><input type=radio name=s value=1> One</label><label><input type=radio name=s value=2 checked> Two</label></fieldset>",
            "",
            &[
                "port: Text \"Net · Port?\"",
                "host: Text \"Net · host\"",
                "s: One \"Size\" [1 \"One\", 2 \"Two\"] =2 other",
            ],
        ),
        (
            "<p>DB?</p><input type=radio name=db value=a> A <input type=radio name=db value=b> B",
            "",
            &["db: One \"DB?\" [a \"A\", b \"B\"] other"],
        ),
        (
            "<p>Enable?</p><label><input type=checkbox name=e> Yes</label><label><input type=checkbox name=f value=1 checked> Force</label>",
            "",
            &[
                "e: Many \"Enable?\" [on \"Yes\"]",
                "f: Many \"Force\" [1 \"예\"] =1",
            ],
        ),
        (
            "<label>G <select name=g><optgroup label=Disk><option value=ds>Small</option></optgroup><option value=x disabled>Old</option><option selected>Big </select></label>",
            "",
            &["g: One \"G\" [ds \"Disk · Small\", Big \"Big\"] =Big"],
        ),
        (
            "<p>F</p><label><input type=checkbox name=c> Logs</label><label><input type=checkbox name=c> Metrics</label><label>B <input name=c></label>",
            "Metrics\nB",
            &["c: Many \"F\" [on \"Logs\"] other"],
        ),
        (
            "<booldeck no=Nah><card name=x yes=Keep><h2>Keep it?</h2><p>More.</p></card><card name=y><img src=\"data:image/png;base64,AA\" alt=\"A cat\"></card></booldeck>",
            "Keep it?\nMore.",
            &[
                "x: One \"Keep it?\" [true \"Keep\", false \"Nah\"]",
                "y: One \"A cat\" [true \"예\", false \"Nah\"]",
            ],
        ),
        (
            "<h3>Plan</h3><ul><li>one <b>two</b></li></ul><p>See <a href=\"https://x.y\">docs</a><br>now <img src=a.png></p><pre>a\n  b</pre><input name=n placeholder=\"your name\">",
            "Plan\n- one two\nSee docs (https://x.y)\nnow [그림: a.png]\na\n  b",
            &["n: Text \"n (your name)\""],
        ),
        (
            "<label>T <textarea name=t>\n<b>x</b> &amp; y\n</textarea></label>",
            "",
            &["t: Text \"T\" =<b>x</b> & y\n lines"],
        ),
        (
            "<p>Q</p><script>w(\"<input name=evil>\")</script><!-- <input name=c> --><button>Go</button><input type=hidden name=h value=1><input name=a>",
            "",
            &["a: Text \"Q\""],
        ),
        (
            "<label>X <input type=file name=x></label><label>C <input type=color name=c value=red></label>",
            "X",
            &["c: Text \"C\" =red"],
        ),
        (
            "<p>Q<label>A <input name=a><p>R<label>B <input name=b>",
            "Q",
            &["a: Text \"A R\"", "b: Text \"B\""],
        ),
        (&long_html, &long, &["a: Text \"a\""]),
    ];
    for (html, text, expected) in table {
        let (_, card) = asked(form(&format!("<form>{html}</form>")));
        assert_eq!(read(&card).0, *text, "{html}");
        assert_eq!(fields(&card), *expected, "{html}");
        assert!(card.complete, "{html}");
        assert_eq!(card.answers, [ChatChoice::Refuse]);
    }
}

#[test]
fn the_cells_of_a_row_share_a_line() {
    let html = "<form><table><tr><th>What</th><th>Value</th></tr><tr><td>Name</td><td><input name=n></td></tr></table></form>";
    let (_, card) = asked(form(html));
    assert_eq!(read(&card).0, "What | Value");
    assert_eq!(fields(&card), ["n: Text \"Name\""]);
}

#[test]
fn the_legends_around_a_field_name_it_as_far_as_a_name_is_long() {
    let legend = |text: &str| format!("<fieldset><legend>{text}</legend>");
    let html = format!("{}{}<input name=a>", legend("Outer"), legend("Inner"));
    let (_, card) = asked(form(&html));
    assert_eq!(fields(&card), ["a: Text \"Outer · Inner · a\""]);

    let deep = legend(&"x".repeat(100)).repeat(2000);
    let (_, card) = asked(form(&format!("{deep}<input name=a>")));
    assert!(read(&card).1[0].label.len() < 1100);
}

#[test]
fn only_the_first_form_counts() {
    let html =
        "<p>before</p><form><p>Q</p><input name=a></form><form><p>Other</p><input name=b></form>";
    let (_, card) = asked(form(html));
    assert_eq!(read(&card).0, "");
    assert_eq!(fields(&card), ["a: Text \"Q\""]);
}

#[test]
fn free_text_is_offered_where_omp_takes_it() {
    let other = |second: &str| {
        let html = format!(
            "<label><input type=radio name=r value=1> A</label><label><input type=radio name=r value=2> {second}</label>"
        );
        asked(form(&html)).1
    };
    for label in [
        "other",
        "OTHER:",
        "Other (specify)",
        "Other database",
        " other… ",
    ] {
        assert!(!read(&other(label)).1[0].other, "{label}");
    }
    for label in [
        "Others",
        "Otherwise",
        "None / Other",
        "Something other",
        "Other_x",
        "기타",
    ] {
        assert!(read(&other(label)).1[0].other, "{label}");
    }
    for html in [
        "<select name=s><option>A</option><option>B</option></select>",
        "<label><input type=radio name=r value=1> A</label>",
    ] {
        assert!(!read(&asked(form(html)).1).1[0].other, "{html}");
    }
}

fn answer(drive: &mut Drive, values: &[(&str, &[&str])]) -> Value {
    let fields = values
        .iter()
        .map(|(name, values)| FieldAnswer {
            name: (*name).into(),
            values: values.iter().map(|&v| v.into()).collect(),
        })
        .collect();
    let step = command(
        drive,
        Command::Answer {
            request: "g1-u".into(),
            answer: ChatAnswer::Fields { fields },
        },
    );
    written(&step)[0].clone()
}

const MIXED: &str = "<input name=a type=radio value=x> X<input name=l type=checkbox value=1><input name=l type=checkbox value=2><input name=n type=number><booldeck><card name=k><p>K?</p></card></booldeck><input name=e>";

#[test]
fn what_goes_back_has_the_shape_of_the_field() {
    let (mut drive, card) = asked(form(MIXED));
    assert!(card.complete);
    let sent = answer(
        &mut drive,
        &[
            ("a", &["x"]),
            ("l", &["1", "2", "1"]),
            ("n", &["5"]),
            ("k", &["false"]),
            ("e", &[""]),
        ],
    );
    assert_eq!(
        sent["data"],
        json!({"a": "x", "k": false, "l": ["1", "2"], "n": 5})
    );
    let (mut drive, _) = asked(form(MIXED));
    assert_eq!(answer(&mut drive, &[])["data"], json!({}));
}

#[test]
fn a_form_that_cannot_be_read_can_only_be_refused() {
    let many: String = (0..51)
        .map(|n| format!("<label>L <input name=f{n}></label>"))
        .collect();
    let many = format!("<p>Fill</p>{many}");
    for html in [
        "<form><p>Fill</p></form>",
        "<p>Fill</p><label>A <input name=a></label>\n…[900 chars elided for RPC frame]",
        "<p>Fill</p><card name=c><p>K?</p></card>",
        // What follows is left out with it, so the card does not show the whole form.
        "<p>Fill</p><label>A <input name=a></label><button>Go<input name=b>",
        &many,
    ] {
        let (mut drive, card) = asked(form(html));
        assert!(!card.complete, "{html}");
        assert_eq!(card.answers, [ChatChoice::Refuse], "{html}");
        assert!(read(&card).0.contains("Fill"), "{html}");
        let sent = answer(&mut drive, &[("a", &["x"])]);
        assert_eq!(sent["cancelled"], true, "{html}");
    }
    // A preset goes back as it is, so one the user cannot see whole cannot be sent.
    let (_, card) = asked(form("<input name=a value=\"x\u{202e}y\">"));
    assert!(!card.complete);
}

#[test]
fn what_a_form_says_is_written_out() {
    let html = "<p>a\u{202e}</p><p>Q</p><label><input type=radio name=r value=\"v\u{202e}\"> l\u{202e}</label>";
    let (mut drive, card) = asked(form(html));
    let (text, given) = read(&card);
    assert_eq!(text, "a\\u{202e}");
    assert_eq!(given[0].options[0].label, "l\\u{202e}");
    assert!(card.complete);
    let sent = answer(&mut drive, &[("r", &["v\u{202e}"])]);
    assert_eq!(sent["data"]["r"], "v\u{202e}");
}

fn assistant(calls: &[&str]) -> Value {
    let content: Vec<Value> = calls
        .iter()
        .map(|name| json!({"type": "toolCall", "id": format!("call-{name}"), "name": name}))
        .collect();
    json!({"type": "message_end", "message": {"role": "assistant", "content": content}})
}

#[test]
fn refusing_a_form_of_an_extension_does_not_stop() {
    let answers = |drive: &mut Drive| {
        let step = fed(drive, form("<input name=a>"));
        request_of(&step.events).answers.clone()
    };
    let mut drive = chat();
    fed(&mut drive, json!({"type": "agent_start"}));
    fed(&mut drive, assistant(&["bash"]));
    assert_eq!(answers(&mut drive), [ChatChoice::Refuse]);
    fed(&mut drive, assistant(&["ask"]));
    assert_eq!(answers(&mut drive), [ChatChoice::RefuseAndStop]);
    let end = json!({"type": "tool_execution_end", "toolCallId": "call-ask", "toolName": "ask",
        "result": {}});
    fed(&mut drive, end);
    assert_eq!(answers(&mut drive), [ChatChoice::Refuse]);
    // Nor after the turn of an `ask` whose end never came.
    fed(&mut drive, assistant(&["ask"]));
    fed(&mut drive, json!({"type": "agent_end", "yielded": true}));
    assert_eq!(answers(&mut drive), [ChatChoice::Refuse]);
}

#[test]
fn a_long_form_is_read_once() {
    let html: String = (0..5000)
        .map(|n| format!("<label for=i{n}>L{n}</label><input id=i{n} name=f{n}>"))
        .collect();
    let (_, card) = asked(form(&format!("<form>{html}</form>")));
    assert!(!card.complete);
    assert_eq!(card.answers, [ChatChoice::Refuse]);
    assert_eq!(read(&card).1[0].label, "L0");
    let all = super::form::card(
        &serde_json::from_value(form(&html)).expect("a request"),
        false,
    );
    let ChatAsk::Question { fields, .. } = all.ask else {
        panic!();
    };
    assert_eq!(fields.len(), 5000);
}

#[test]
fn the_state_holds_no_answer() {
    let (mut drive, _) = asked(form("<input name=a value=preset-by-the-model>"));
    assert!(!drive.adapter.save().state.contains("preset-by-the-model"));
    let sent = answer(&mut drive, &[("a", &["typed-by-the-user"])]);
    assert_eq!(sent["data"]["a"], "typed-by-the-user");
    assert!(!drive.adapter.save().state.contains("typed-by-the-user"));
}

/// Each line of the run with a form makes a card; gives them with their lines.
fn cards(run: &Replay) -> Vec<(usize, ChatRequest)> {
    run.events
        .iter()
        .filter(|(_, events)| {
            events
                .iter()
                .any(|e| matches!(e, Event::Item(u) if matches!(u.body, ChatItemBody::Request(_))))
        })
        .map(|(line, events)| (*line, request_of(events).clone()))
        .collect()
}

fn closes(run: &Replay) -> Vec<usize> {
    run.events
        .iter()
        .filter(|(_, events)| {
            let closed = |e: &Event| matches!(e, Event::RequestClosed { .. });
            events.iter().any(closed)
        })
        .map(|(line, _)| *line)
        .collect()
}

fn answers(run: &Replay) -> Vec<(usize, Value)> {
    run.writes
        .iter()
        .filter(|(_, sent)| sent["type"] == "extension_ui_response")
        .cloned()
        .collect()
}

#[test]
fn each_form_is_read_as_recorded() {
    let of_ask = [
        "db: One \"Database\" [sqlite \"SQLite\", redis \"Redis\"] =sqlite other",
        "extra: Many \"Extras\" [logs \"Logs\", metrics \"Metrics\"] other",
        "days: Number \"Days\" =30",
        "note: Text \"Note\" lines",
    ];
    let recorded_answer = |name: &str, line| (line, recorded(name, line));
    let cancelled = |name: &str, line: usize, asked: usize| {
        let id = recorded(name, asked)["id"].clone();
        let sent = json!({"type": "extension_ui_response", "id": id, "cancelled": true});
        (line, sent)
    };
    for (name, asked, closed, written) in [
        (
            "ask",
            vec![18, 34],
            vec![22, 36],
            vec![recorded_answer("ask", 22), recorded_answer("ask", 36)],
        ),
        (
            "ask_data",
            vec![18, 34, 48],
            vec![22, 36, 50],
            vec![
                recorded_answer("ask_data", 22),
                recorded_answer("ask_data", 36),
                // The recorded client also said that its time was up.
                cancelled("ask_data", 50, 48),
            ],
        ),
        ("ask_timeout", vec![18], vec![22], vec![]),
        ("stop_form", vec![18], vec![22], vec![]),
        ("steer_form", vec![18], vec![22], vec![]),
    ] {
        let run = replay(Family::Omp, name, &Play::default());
        let got = cards(&run);
        let lines: Vec<usize> = got.iter().map(|(line, _)| *line).collect();
        assert_eq!(lines, asked, "{name}");
        assert_eq!(closes(&run), closed, "{name}");
        assert_eq!(answers(&run), written, "{name}");
        for (_, card) in &got {
            assert_eq!(read(card).0, "", "{name}");
            assert_eq!(card.answers, [ChatChoice::RefuseAndStop], "{name}");
            assert!(card.complete, "{name}");
            if name.starts_with("ask") {
                assert_eq!(fields(card), of_ask, "{name}");
            } else {
                assert_eq!(fields(card), ["a: Text \"a\""], "{name}");
            }
        }
    }
    let run = replay(Family::Omp, "ask", &Play::default());
    let interrupted = Event::TurnEnded {
        turn: "g1-t1".into(),
        end: TurnEnd::Interrupted,
    };
    assert!(run.at(47).contains(&interrupted), "{:?}", run.at(47));

    let run = replay(Family::Omp, "form", &Play::default());
    let got = cards(&run);
    let lines: Vec<usize> = got.iter().map(|(line, _)| *line).collect();
    assert_eq!(lines, [18, 47, 76, 105, 134]);
    assert_eq!(closes(&run), [19, 48, 78, 106, 136]);
    let of_form = [
        "kind: One \"Kind\" [a \"Alpha\", b \"Beta\"] =b",
        "tags: Many \"Tags\" [x \"X\", y \"Y\"] =y",
        "agree: Many \"I agree\" [yes \"예\"]",
        "plain: Many \"No value\" [on \"예\"]",
        "when: Date \"When\" =2026-12-24",
        "mail: Text \"Mail\"",
        "size: Number \"Size (1~9)\" =3",
        "word: Text \"Word\" secret",
        "where: One \"Where\" [here \"Here\", there \"There\"] other",
    ];
    let of_deck = [
        "c1: One \"Keep the first?\" [true \"Keep\", false \"Drop\"]",
        "c2: One \"And the second?\" [true \"Sure\", false \"Drop\"]",
        "c3: One \"Third?\" [true \"Keep\", false \"Drop\"]",
    ];
    for (line, card) in &got {
        let (text, expected) = if *line < 100 {
            (
                "omp가 비밀번호 칸에 적은 답을 모델에 보냅니다.\nSetup\nPick what to do.",
                &of_form[..],
            )
        } else {
            ("And the second?\nMore text.", &of_deck[..])
        };
        assert_eq!(read(card).0, text, "form:{line}");
        assert_eq!(fields(card), expected, "form:{line}");
        assert!(card.complete, "form:{line}");
    }
    // What differs from the recording: `token` is no field, an empty list is left out, and the
    // shapes the recorded client got wrong on purpose are right.
    let data: Vec<Value> = answers(&run)
        .into_iter()
        .map(|(_, sent)| sent["data"].clone())
        .collect();
    assert_eq!(
        data,
        [
            json!({"kind": "a", "tags": ["x", "y"], "agree": "yes", "plain": "on",
                "when": "2027-01-02", "mail": "me@localhost", "size": 5, "word": "w",
                "where": "elsewhere"}),
            json!({"kind": "a", "size": 7, "when": "not a date", "mail": "no mail"}),
            json!({"kind": "zzz", "tags": ["x"], "agree": "true", "size": 99}),
            json!({"c1": true, "c2": false}),
            json!({"c1": true, "c2": false, "c3": true}),
        ]
    );
}

#[test]
fn review_marked_secrets_never_leave_with_a_preset() {
    let mut line = form("<input type=password name=p value=private><input name=t value=private>");
    line["secret"] = true.into();
    let (_, request) = asked(line);
    let (text, fields) = read(&request);
    assert_eq!(fields.len(), 2);
    assert!(fields.iter().all(|f| f.secret && f.preset.is_empty()));
    assert!(text.contains("모델"));
    assert!(
        !serde_json::to_string(&request)
            .expect("encoded request")
            .contains("private")
    );
}

#[test]
fn look_a_secret_number_has_no_default_and_warns_about_the_model() {
    let mut line = form(
        "<input type=number name=pin value=123456><input type=date name=day value=2001-01-01>",
    );
    line["secret"] = true.into();
    let (_, card) = asked(line);
    let (text, fields) = read(&card);
    assert!(text.contains("모델"));
    assert!(
        fields
            .iter()
            .all(|field| field.secret && field.preset.is_empty())
    );
    assert!(!format!("{card:?}").contains("123456"));
}

#[test]
fn look_a_sensitive_control_without_a_masked_input_is_declined() {
    let mut line =
        form("<select name=secret><option value=private selected>Secret</option></select>");
    line["secret"] = true.into();
    let (_, request) = asked(line);
    assert!(!request.complete && read(&request).1.is_empty());
    assert!(!format!("{request:?}").contains("private"));
}
