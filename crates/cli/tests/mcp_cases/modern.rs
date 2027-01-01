use super::{Mcp, TestDaemon, names};
use serde_json::{Value, json};

fn meta() -> Value {
    json!({"io.modelcontextprotocol/protocolVersion":"2026-07-28",
        "io.modelcontextprotocol/clientCapabilities":{}})
}
fn request(method: &str) -> Value {
    json!({"jsonrpc":"2.0","method":method,"id":"modern","params":{"_meta":meta()}})
}
fn complete(reply: &Value, cacheable: bool) {
    assert_eq!(reply["id"], "modern");
    assert_eq!(reply["result"]["resultType"], "complete", "{reply}");
    let info = &reply["result"]["_meta"]["io.modelcontextprotocol/serverInfo"];
    assert_eq!(info["name"], "devbox");
    assert_eq!(info["version"], devbox_cli::VERSION);
    if cacheable {
        assert_eq!(reply["result"]["ttlMs"], 0);
        assert_eq!(reply["result"]["cacheScope"], "private");
    }
}

#[test]
fn discover_and_inline_requests_use_per_request_metadata_and_keep_writes_off() {
    let d = TestDaemon::fixture();
    let mut m = Mcp::start(&d);
    let listed = m.call(request("tools/list"));
    complete(&listed, true);
    assert!(
        !names(&listed)
            .iter()
            .any(|name| name == "devbox_agent_send")
    );
    let found = m.call(request("server/discover"));
    complete(&found, true);
    assert_eq!(found["result"]["capabilities"], json!({"tools":{}}));
    assert_eq!(
        found["result"]["supportedVersions"],
        json!(["2026-07-28", "2025-11-25", "2025-06-18"])
    );
    let mut call = request("tools/call");
    call["params"]["name"] = json!("devbox_agent_send");
    call["params"]["arguments"] = json!({"id":"owned","text":"test"});
    let denied = m.call(call);
    complete(&denied, false);
    assert_eq!(denied["result"]["isError"], true);
    assert_eq!(
        m.call(json!({"jsonrpc":"2.0","method":"tools/list","id":4}))["error"]["code"],
        -32602
    );
    m.finish();
}

#[test]
fn invalid_modern_fields_never_downgrade_to_a_write_or_an_unverified_version() {
    let d = TestDaemon::fixture();
    d.write_config("[mcp]\nwrite=true\n");
    let mut m = Mcp::start(&d);
    let mut call = request("tools/call");
    call["params"]["name"] = json!("devbox_run_task");
    call["params"]["arguments"] = json!({"projectId":"owned","id":"blocked"});
    let mut misplaced = call.clone();
    misplaced["params"]
        .as_object_mut()
        .expect("params")
        .remove("_meta");
    misplaced["_meta"] = meta();
    assert_eq!(m.call(misplaced)["error"]["code"], -32602);
    for fields in [
        r#""extensions":{"example/test":null,"example\u002ftest":{}}"#,
        r#""roots":null,"roots":{}"#,
        r#""sampling":{"tools":false,"tools":{}}"#,
    ] {
        let request = call.to_string().replace(
            r#""io.modelcontextprotocol/clientCapabilities":{}"#,
            &format!(r#""io.modelcontextprotocol/clientCapabilities":{{{fields}}}"#),
        );
        assert!(request.contains(fields));
        m.raw(&request);
        assert_eq!(m.read()["error"]["code"], -32602);
    }
    for invalid in [
        Value::Null,
        json!({"io.modelcontextprotocol/protocolVersion":"2026-07-28"}),
        json!({"io.modelcontextprotocol/clientCapabilities":{}}),
        json!({"io.modelcontextprotocol/clientInfo":{"name":"x","version":"1"}}),
        json!({"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":[]}),
        json!({"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{"extensions":{"example/test":null}}}),
        json!({"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{},"io.modelcontextprotocol/clientInfo":null}),
    ] {
        call["params"]["_meta"] = invalid;
        let denied = m.call(call.clone());
        assert_eq!(denied["error"]["code"], -32602, "{denied}");
    }
    call["params"]["_meta"] = meta();
    call["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"] = json!("2099-01-01");
    let denied = m.call(call);
    assert_eq!(denied["error"]["code"], -32022);
    assert_eq!(denied["error"]["data"]["requested"], "2099-01-01");
    assert_eq!(denied["error"]["data"]["supported"][0], "2026-07-28");
    let unmarked = m.tool(
        "devbox_run_task",
        json!({"projectId":"owned","id":"blocked"}),
    );
    assert_eq!(unmarked["error"]["code"], -32602);
    m.finish();
}

#[test]
fn a_legacy_initialize_selects_only_a_supported_legacy_revision() {
    let d = TestDaemon::fixture();
    for (version, want) in [
        ("2025-06-18", "2025-06-18"),
        ("2025-11-25", "2025-11-25"),
        ("2026-07-28", "2025-11-25"),
    ] {
        let mut m = Mcp::start(&d);
        let first=m.call(json!({"jsonrpc":"2.0","method":"initialize","id":"open","params":{
            "protocolVersion":version,"clientInfo":{"name":"fixture","version":"1"},"capabilities":{}
        }}));
        assert_eq!(first["result"]["protocolVersion"], want);
        assert!(first["result"].get("resultType").is_none());
        complete(&m.call(request("tools/list")), true);
        let list = m.call(json!({"jsonrpc":"2.0","id":"old","method":"tools/list"}));
        assert!(list["result"]["tools"].is_array());
        assert!(list["result"].get("resultType").is_none());
        m.finish();
    }
}

#[test]
fn blocked_stdout_does_not_pin_the_general_server() {
    use super::support::{ChildGuard, exits};
    use std::{io::Write, process::Stdio};
    let d = TestDaemon::fixture();
    let mut child = ChildGuard(
        d.environment(env!("CARGO_BIN_EXE_devbox"))
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("owned process"),
    );
    let mut input = child.0.stdin.take().expect("stdin");
    let line=json!({"jsonrpc":"2.0","id":"a".repeat(768*1024),"method":"tools/list","params":{"_meta":meta()}}).to_string();
    writeln!(input, "{line}").expect("single complete line");
    // Keep both pipes open but never drain the large response.
    assert!(exits(child).success());
    drop(input);
}
