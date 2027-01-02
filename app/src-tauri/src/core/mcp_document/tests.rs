use super::*;

#[test]
fn native_only_windows_and_unrecognized_webviews_are_not_custom_command_callers() {
    for caller in [
        "",
        "mcp",
        "mcp-view-123",
        "popout-mcp-1",
        "popout-note-../view",
        "Main",
    ] {
        for command in [
            "rpc_send",
            "open_external",
            "mcp_window_open",
            "mcp_window_action",
        ] {
            assert!(!caller_allowed(caller, command), "{caller} {command}");
        }
    }
    for caller in [
        "popout-capture-main",
        "popout-agents-grid-main",
        "popout-agent-74",
        "popout-terminal-6162",
        "popout-note-6601",
        "popout-code-main",
    ] {
        assert!(caller_allowed(caller, "rpc_send"));
        assert!(!caller_allowed(caller, "mcp_window_open"));
        assert!(!caller_allowed(caller, "mcp_window_action"));
    }
    assert!(caller_allowed("main", "rpc_attach"));
    assert!(caller_allowed("main", "mcp_window_open"));
    assert!(caller_allowed("main", "mcp_window_action"));
}

#[test]
fn two_static_origins_only_and_no_server_content_in_the_top_document() {
    for other in [
        "file:///host.html",
        "https://host.devbox.invalid",
        "https://sandbox.devbox.invalid/extra",
        "https://host.devbox.invalid/#",
        "https://site.invalid/",
        "http://host.devbox.invalid/",
        "about:blank",
    ] {
        assert!(document(other).is_none());
    }
    let (top, host_policy) = document(HOST_URL).expect("static host");
    let (outer, sandbox_policy) = document(SANDBOX_URL).expect("static proxy");
    assert!(top.contains("allow-scripts allow-same-origin"));
    assert!(top.contains("e.source === proxy.contentWindow"));
    assert!(top.contains("e.origin === origin"));
    assert!(!top.contains("srcdoc"));
    assert!(!outer.contains("chrome.webview"));
    assert!(outer.contains("frame-src 'none'"));
    assert!(outer.contains("view.srcdoc"));
    assert!(!outer.contains("allow-same-origin"));
    for policy in [host_policy, sandbox_policy] {
        for required in [
            "Content-Security-Policy: default-src 'none'",
            "connect-src 'none'",
            "object-src 'none'",
            "base-uri 'none'",
            "worker-src 'none'",
            "form-action 'none'",
            "Permissions-Policy:",
            "geolocation=()",
            "camera=()",
            "microphone=()",
            "usb=()",
            "Cache-Control: no-store",
            "Referrer-Policy: no-referrer",
        ] {
            assert!(policy.contains(required), "{required}");
        }
        assert!(!policy.contains("unsafe-eval"));
        assert!(!policy.contains(" *"));
    }
    assert!(host_policy.contains("frame-src https://sandbox.devbox.invalid"));
    assert!(host_policy.contains("frame-ancestors 'none'"));
    assert!(sandbox_policy.contains("frame-ancestors https://host.devbox.invalid"));
}
#[test]
fn messages_and_sessions_are_canonical_and_bounded() {
    assert!(session_key("41414141-4242-4fff-8abc-123456789012"));
    for other in [
        "",
        "41414141-4242-4fff-0abc-123456789012",
        "41414141-4242-4fff-8ABC-123456789012",
        "00000000-0000-0000-0000-000000000000",
        "00000000-0000-4000-8000-00000000000/",
    ] {
        assert!(!session_key(other));
    }
    assert!(valid_message(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#));
    assert!(valid_message(
        r#"{"jsonrpc":"2.0","method":"ui/initialize"}"#
    ));
    for raw in [
        "",
        "{}",
        "null",
        "[]",
        r#"{"method":"ui/message"}"#,
        r#"{"jsonrpc":"2.0"}"#,
        r#"{"jsonrpc":"2.0","method":"ui/initialize"} false"#,
    ] {
        assert!(!valid_message(raw));
    }
    assert!(!valid_message(&format!(
        r#"{{"jsonrpc":"2.0","id":1,"result":"{}"}}"#,
        "x".repeat(1_048_576)
    )));
}
