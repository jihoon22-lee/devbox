use super::{ConnectionConfig, ExternalProtocol, Method, Transport, Url, validated};

fn options(endpoint: &str) -> ConnectionConfig {
    ConnectionConfig {
        name: "owned".into(),
        endpoint: endpoint.into(),
        card_url: None,
        secret_ref: None,
        protocol: ExternalProtocol::A2a,
        write: false,
    }
}

#[test]
fn local_http_and_registered_https_only_with_no_inferred_credentials_or_query() {
    for endpoint in [
        "http://127.0.0.1:3210/service",
        "http://localhost:8080",
        "http://[::1]:9988/work",
        "https://agent.test/project",
    ] {
        assert!(validated(options(endpoint)).is_ok(), "{endpoint}");
    }
    for endpoint in [
        "http://192.168.1.20/api",
        "http://localhost.test",
        "ws://localhost",
        "https://name:secret@agent.test",
        "https://agent.test/?key=owned",
        "https://agent.test/#fragment",
        "https://agent.test/%2e%2e/hidden",
        "https://agent.test/a/../b",
        "file:///tmp/mcp",
        "http://localhost.evil",
        "http://example.test\\@localhost/",
    ] {
        assert!(validated(options(endpoint)).is_err(), "{endpoint}");
    }
    let mut config = options("https://agent.test/custom");
    config.card_url = Some("https://other.test/card".into());
    assert!(validated(config).is_err());
}

#[test]
fn pinned_transport_never_routes_to_an_arbitrary_service_or_honours_a_redirect() {
    let t = Transport::fixture(
        "https://agent.test/agents/dev",
        Some("https://agent.test/agents/dev/.well-known/agent-card.json"),
    );
    for (method, path, allowed) in [
        (
            Method::GET,
            "https://agent.test/agents/dev/.well-known/agent-card.json",
            true,
        ),
        (Method::POST, "https://agent.test/agents/dev", true),
        (
            Method::GET,
            "https://agent.test/agents/dev/tasks?pageSize=10&historyLength=0",
            true,
        ),
        (
            Method::POST,
            "https://agent.test/agents/dev/tasks/owned:cancel",
            true,
        ),
        (
            Method::GET,
            "https://agent.test/agents/dev/tasks/owned",
            true,
        ),
        (
            Method::GET,
            "https://agent.test/agents/dev/tasks/one%20two",
            true,
        ),
        (
            Method::GET,
            "https://agent.test/agents/dev/tasks/%ED%95%9C",
            true,
        ),
        (
            Method::GET,
            "https://agent.test/agents/dev/tasks/x%2Fy",
            false,
        ),
        (
            Method::GET,
            "https://agent.test/agents/dev/tasks/%252F",
            false,
        ),
        (
            Method::POST,
            "https://agent.test/agents/dev/message:send",
            true,
        ),
        (
            Method::GET,
            "https://agent.test/agents/dev/tasks/owned/other",
            false,
        ),
        (
            Method::GET,
            "https://agent.test/agents/dev/tasks?redirect=https://other.test",
            false,
        ),
        (Method::POST, "https://agent.test/not-registered", false),
        (
            Method::POST,
            "https://agent.test/agents/developer/message:send",
            false,
        ),
        (Method::POST, "https://agent.test:8443/agents/dev", false),
        (Method::DELETE, "https://agent.test/agents/dev", false),
        (
            Method::GET,
            "https://other.test/agents/dev/tasks/owned",
            false,
        ),
    ] {
        assert_eq!(
            t.request(method, &Url::parse(path).expect("URL")).is_ok(),
            allowed,
            "{path}"
        );
    }
}
