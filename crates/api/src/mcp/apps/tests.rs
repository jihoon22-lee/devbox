use super::*;
use crate::mcp::wire;

const PATH: &str = "ui://demo/view.html";
const EXTRA: &str = "ui://demo/details.html";

fn tools() -> Value {
    json!({"tools":[
        {"name":"display","inputSchema":{"type":"object"},"_meta":{"ui/resourceUri":PATH}},
        {"name":"app","inputSchema":{"type":"object"},"_meta":{"ui":{"visibility":["app"]}}},
        {"name":"hidden","inputSchema":{"type":"object"},"_meta":{"ui":{"visibility":["model"]}}}
    ]})
}
fn html(uri: &str) -> Value {
    json!({"contents":[{"uri":uri,"mimeType":MIME,"text":"<main>hello</main>"}]})
}
fn origin() -> Ticket {
    Ticket::Source {
        name: "display".into(),
        arguments: "{}".into(),
    }
}
fn call() -> Value {
    json!({"content":[{"type":"text","text":"first"}]})
}
fn entry() -> Apps {
    let mut apps = Apps::default();
    let mask = Redactor::default();
    apps.capture("catalog", Ticket::Catalog(None), &tools(), &mask)
        .expect("capture the complete fixture tool catalog");
    apps.capture("source", origin(), &call(), &mask)
        .expect("capture the original display result");
    apps
}
fn open(id: &str) -> Input {
    Input::Open {
        result_id: id.into(),
        uri: PATH.into(),
    }
}
fn pending(flow: Flow) -> Work {
    let Flow::Send(Job {
        ticket: Ticket::View(work),
        ..
    }) = flow
    else {
        panic!("view RPC required");
    };
    *work
}
fn active() -> (Apps, String) {
    let mut app = entry();
    let mask = Redactor::default();
    let step = pending(
        app.command(open("source"), &mask)
            .expect("request the original view resource"),
    );
    let Flow::Reply(Event::Opened { view, .. }) = app
        .finish(step, html(PATH), &mask)
        .expect("open the matching HTML resource")
    else {
        panic!("no view")
    };
    (app, view)
}
fn prepare(view: &str, name: &str, args: &str) -> Input {
    Input::Prepare {
        view: view.into(),
        name: name.into(),
        arguments_json: args.into(),
    }
}
fn approve(view: &str, expect: &str) -> Input {
    Input::Approve {
        view: view.into(),
        expect: expect.into(),
        name: "app".into(),
        arguments_json: "{}".into(),
    }
}

#[test]
fn tool_list_changes_are_observed_for_both_generations() {
    assert!(matches!(
        wire::decode(br#"{"jsonrpc":"2.0","method":"notifications/tools/list_changed"}"#),
        Ok(wire::Packet::CatalogChanged)
    ));
    assert!(matches!(
        wire::decode(br#"{"jsonrpc":"2.0","method":"notifications/progress","params":{}}"#),
        Ok(wire::Packet::Notification)
    ));
    assert!(
        wire::decode_for(
            br#"{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"a","\u006eame":"b"}]}}"#,
            true
        )
        .is_err()
    );
}

#[test]
fn one_exact_resource_accepts_utf8_html_or_a_decoded_blob_and_no_extra_privileges() {
    let mask = Redactor::default();
    let mut source = html(PATH);
    assert_eq!(
        safe::content(&source, PATH, &mask).expect("read inline HTML"),
        "<main>hello</main>"
    );
    source["contents"][0] =
        json!({"uri":PATH,"mimeType":MIME,"blob":data_encoding::BASE64.encode("보임".as_bytes())});
    assert_eq!(
        safe::content(&source, PATH, &mask).expect("decode a UTF-8 HTML blob"),
        "보임"
    );
    for bad in [
        json!({"contents":[]}),
        html(EXTRA),
        json!({"contents":[{"uri":PATH,"mimeType":"text/html","text":"x"}]}),
        json!({"contents":[{"uri":PATH,"mimeType":MIME,"blob":"YQ==","text":"x"}]}),
        json!({"contents":[{"uri":PATH,"mimeType":MIME,"blob":"/w=="}]}),
        json!({"contents":[html(PATH)["contents"][0],html(PATH)["contents"][0]]}),
    ] {
        assert_eq!(safe::content(&bad, PATH, &mask), Err("view_resource"));
    }
    for meta in [
        json!({"domain":"other.invalid"}),
        json!({"permissions":{"microphone":{}}}),
        json!({"csp":{"connectDomains":["https://other.invalid"]}}),
        json!({"csp":{"resourceDomains":["https://assets.invalid"]}}),
    ] {
        source["contents"][0]["_meta"] = json!({"ui":meta});
        assert_eq!(safe::content(&source, PATH, &mask), Err("view_permissions"));
    }
}

#[test]
fn only_current_or_explicitly_listed_ui_resources_can_be_read() {
    let (mut app, view) = active();
    let mask = Redactor::default();
    let read = |uri: &str| Input::Read {
        uri: uri.into(),
        view: view.clone(),
    };
    assert!(app.command(read(PATH), &mask).is_ok());
    assert!(app.command(read(EXTRA), &mask).is_err());
    let request = pending(
        app.command(
            Input::List {
                view: view.clone(),
                what: McpList::Resources,
            },
            &mask,
        )
        .expect("request the active view resource list"),
    );
    let entries = json!({"resources":[
        {"uri":EXTRA,"name":"within","mimeType":MIME},
        {"uri":"file:///tmp/foo","name":"local","mimeType":MIME},
        {"uri":"https://other.invalid","name":"remote","mimeType":MIME},
        {"uri":"ui://demo/hidden","name":"denied","mimeType":MIME,"_meta":{"ui":{"domain":"unsupported"}}}
    ]});
    let Flow::Reply(Event::Result { json, .. }) = app
        .finish(request, entries, &mask)
        .expect("filter the resource list for the active view")
    else {
        panic!("list")
    };
    assert_eq!(
        serde_json::from_str::<Value>(&json).expect("filtered resource list JSON")["resources"]
            .as_array()
            .expect("filtered resources must be an array")
            .len(),
        1
    );
    assert!(app.command(read(EXTRA), &mask).is_ok());
    for bad in [
        "file:///tmp/foo",
        "https://other.invalid",
        "ui://demo/hidden",
        "ui://demo/../main",
        "ui://demo/%2f",
    ] {
        assert!(app.command(read(bad), &mask).is_err());
    }
    assert!(
        app.command(
            Input::List {
                view,
                what: McpList::Prompts
            },
            &mask
        )
        .is_err()
    );
}

#[test]
fn secret_arguments_results_metadata_and_binary_html_do_not_become_views() {
    let secret = "private-fixture";
    let mask = Redactor::new([secret]).expect("build the fixture secret mask");
    let mut app = entry();
    let nested = json!({"payload":"{\"value\":\"priv\\u0061te-fixture\"}"});
    for args in [
        r#"{"token":"fixture"}"#,
        r#"{"body":"private-fixture"}"#,
        &nested.to_string(),
    ] {
        assert_eq!(safe::arguments(args, &mask), Err("view_sensitive"));
    }
    let mut payload = call();
    payload["content"][0]["text"] = json!(nested.to_string());
    assert_eq!(
        app.capture("leak", origin(), &payload, &mask),
        Err("view_sensitive")
    );
    assert!(app.command(open("leak"), &mask).is_err());
    Apps::mask(&mut payload, &mask);
    assert_eq!(payload["content"][0]["text"], crate::REDACTED);
    let mut blob = json!({"nested":{"blob":data_encoding::BASE64.encode(secret.as_bytes())}});
    assert_eq!(safe::json_text(&blob, &mask), Err("view_sensitive"));
    Apps::mask(&mut blob, &mask);
    assert_eq!(blob["nested"]["blob"], crate::REDACTED);
    for data in [
        json!({"uri":PATH,"mimeType":MIME,"text":secret}),
        json!({"uri":PATH,"mimeType":MIME,"text":"x","_meta":{"private":secret}}),
        json!({"uri":PATH,"mimeType":MIME,"blob":data_encoding::BASE64.encode(secret.as_bytes())}),
    ] {
        assert_eq!(
            safe::content(&json!({"contents":[data]}), PATH, &mask),
            Err("view_sensitive")
        );
    }
    let rotated =
        Redactor::new(["first"]).expect("rotate the mask to cover the saved display result");
    assert!(app.command(open("source"), &rotated).is_err());
}

#[test]
fn a_grant_is_consumed_on_dismissal_and_bound_to_this_view_and_session() {
    let (mut app, view) = active();
    let (mut other, second) = active();
    let mask = Redactor::default();
    assert!(app.reserve("i1"));
    assert!(!app.reserve("i1"));
    for args in ["null", "[]", "{}{}", "{", "{\"key\":0,\"k\\u0065y\":1}"] {
        assert!(app.command(prepare(&view, "app", args), &mask).is_err());
    }
    for name in ["hidden", "not-listed"] {
        assert!(app.command(prepare(&view, name, "{}"), &mask).is_err());
    }
    let Flow::Reply(Event::Approval { expect, .. }) = app
        .command(prepare(&view, "app", "{}"), &mask)
        .expect("prepare an approval for dismissal")
    else {
        panic!("approval")
    };
    assert!(other.command(approve(&view, &expect), &mask).is_err());
    assert!(other.command(approve(&second, &expect), &mask).is_err());
    assert!(
        app.command(
            Input::Dismiss {
                view: view.clone(),
                expect: expect.clone()
            },
            &mask
        )
        .is_ok()
    );
    assert!(app.command(approve(&view, &expect), &mask).is_err());
    let Flow::Reply(Event::Approval { expect, .. }) = app
        .command(prepare(&view, "app", "{}"), &mask)
        .expect("prepare a new approval after dismissal")
    else {
        panic!("second approval")
    };
    app.prepared("pending");
    app.cancelled("pending");
    assert!(app.command(approve(&view, &expect), &mask).is_err());
    let Flow::Reply(Event::Approval { expect, .. }) = app
        .command(prepare(&view, "app", "{}"), &mask)
        .expect("prepare a new approval after cancellation")
    else {
        panic!("third approval")
    };
    app.close();
    assert!(app.command(approve(&view, &expect), &mask).is_err());
}

#[test]
fn no_failed_call_or_incomplete_catalog_can_supply_a_view_and_receipts_are_bounded() {
    let mask = Redactor::default();
    let mut app = entry();
    app.capture(
        "failed",
        origin(),
        &json!({"content":[],"isError":true}),
        &mask,
    )
    .expect("accept a tool error without opening a view");
    assert!(app.command(open("failed"), &mask).is_err());
    for i in 0..9 {
        app.capture(&i.to_string(), origin(), &call(), &mask)
            .expect("capture another result before checking eviction");
    }
    assert!(app.command(open("0"), &mask).is_err());
    assert!(app.command(open("8"), &mask).is_ok());
    app.invalidate();
    assert!(app.command(open("8"), &mask).is_err());
    let mut page = tools();
    page["nextCursor"] = json!("next");
    app.capture("catalog", Ticket::Catalog(None), &page, &mask)
        .expect("capture the first tool catalog page");
    assert!(app.capture("not-ready", origin(), &call(), &mask).is_err());
    assert!(
        app.capture(
            "duplicate",
            Ticket::Catalog(Some("next".into())),
            &tools(),
            &mask
        )
        .is_err()
    );
}

#[test]
fn each_boundary_is_checked_before_any_size_expansion_reaches_the_host() {
    let mask = Redactor::default();
    assert_eq!(
        safe::arguments(&" ".repeat(MAX_JSON + 1), &mask),
        Err("view_too_large")
    );
    let item = json!({"uri":PATH,"mimeType":MIME,"text":"x".repeat(384*1024+1)});
    assert_eq!(
        safe::content(&json!({"contents":[item]}), PATH, &mask),
        Err("view_too_large")
    );
    assert!(matches!(
        output(Event::Opened {
            view: "v".into(),
            tool: "t".into(),
            uri: PATH.into(),
            html: "\u{0001}".repeat(384 * 1024),
            input_json: "{}".into(),
            result_json: "{}".into(),
        }),
        Err("view_too_large")
    ));
}

#[test]
fn ambiguous_or_unbounded_embedded_documents_are_hidden_without_losing_prose_and_code() {
    let mask = Redactor::default();
    let large = json!({"numbers":vec![0;16_385],"token":"private"}).to_string();
    for text in [
        large,
        r#"[1/2] {"token":"private"} [OK]"#.into(),
        r#"[1,{"token":"private"}]"#.into(),
        r#"{"token":"private","\u0074oken":"duplicate"}"#.into(),
    ] {
        let mut result = json!({"content":[{"type":"text","text":text}]});
        assert_eq!(safe::json_text(&result, &mask), Err("view_sensitive"));
        Apps::mask(&mut result, &mask);
        assert_eq!(result["content"][0]["text"], crate::REDACTED);
    }
    for text in [
        "[INFO] finished",
        "[1/2] compile [OK]",
        "{ return true; }",
        "{some code} followed by prose",
        "[status]",
    ] {
        let mut raw = json!(text);
        assert!(safe::json_text(&raw, &mask).is_ok());
        Apps::mask(&mut raw, &mask);
        assert_eq!(raw, text);
    }
    let secret = Redactor::new(["compile"]).expect("mask progress text");
    let line = json!("[1/2] compile [OK]");
    assert_eq!(safe::json_text(&line, &secret), Err("view_sensitive"));
    assert!(!secret.text(&line.to_string()).contains("compile"));
}

#[test]
fn resource_permissions_replace_atomically_only_after_all_pages_and_revoke_on_failure() {
    let (mut app, view) = active();
    let mask = Redactor::default();
    let list = || Input::List {
        view: view.clone(),
        what: McpList::Resources,
    };
    let read = |uri: &str| Input::Read {
        view: view.clone(),
        uri: uri.into(),
    };
    let item = |uri: &str| json!({"uri":uri,"name":"fixture","mimeType":MIME});
    let second = "ui://demo/other";
    let first = pending(
        app.command(list(), &mask)
            .expect("request initial resources"),
    );
    app.finish(first, json!({"resources":[item(EXTRA)]}), &mask)
        .expect("accept the initial resource list");
    assert!(app.command(read(EXTRA), &mask).is_ok());
    let refresh = pending(app.command(list(), &mask).expect("refresh resources"));
    assert!(app.command(read(EXTRA), &mask).is_err());
    let next = pending(
        app.finish(
            refresh,
            json!({"resources":[item(second)],"nextCursor":"next"}),
            &mask,
        )
        .expect("request the second page without granting access"),
    );
    assert!(app.command(read(second), &mask).is_err());
    let Flow::Reply(Event::Result { json, .. }) = app
        .finish(next, json!({"resources":[item(PATH)]}), &mask)
        .expect("complete the resource refresh")
    else {
        panic!("complete list")
    };
    assert_eq!(
        serde_json::from_str::<Value>(&json).expect("combined resource list JSON")["resources"]
            .as_array()
            .expect("combined resources must be an array")
            .len(),
        2
    );
    assert!(app.command(read(EXTRA), &mask).is_err());
    assert!(app.command(read(second), &mask).is_ok());
    for failure in [
        json!({"resources":[item(EXTRA),item(EXTRA)]}),
        json!({"resources":[item(EXTRA)],"nextCursor":12}),
        json!({"resources":(0..257).map(|n|item(&format!("ui://demo/{n}"))).collect::<Vec<_>>()}),
    ] {
        let step = pending(
            app.command(list(), &mask)
                .expect("start a new resource listing"),
        );
        assert!(app.finish(step, failure, &mask).is_err());
        for removed in [EXTRA, second, "ui://demo/0"] {
            assert!(app.command(read(removed), &mask).is_err());
        }
        assert!(app.command(read(PATH), &mask).is_ok());
    }
}

#[test]
fn a_superseded_inspector_page_cannot_restore_permissions() {
    let (mut app, view) = active();
    let mask = Redactor::default();
    let list = || McpInput::List {
        id: "l".into(),
        what: McpList::Resources,
        cursor: None,
    };
    let old = app.inspect(&list(), &mask, 0);
    let fresh = app.inspect(&list(), &mask, 0);
    app.capture("new", fresh, &json!({"resources":[]}), &mask)
        .expect("accept the newer empty inspector page");
    let late = json!({"resources":[{"uri":EXTRA,"name":"fixture","mimeType":MIME}]});
    assert!(app.capture("old", old, &late, &mask).is_err());
    assert!(
        app.command(
            Input::Read {
                view,
                uri: EXTRA.into()
            },
            &mask
        )
        .is_err()
    );
}
