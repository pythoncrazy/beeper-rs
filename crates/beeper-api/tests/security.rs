//! The security regressions of the Desktop API server: the forged `Host` and `Origin` of a DNS rebinding attack,
//! and the isolation of the demo token. The duplicate-header refusals live in `http.rs`, and the at-rest regressions
//! (the sealed token, the private file modes) in `crates/beeper-core/tests/security.rs`.

use beeper_api::server::serve_http;
use beeper_core::config::CentralConfig;
use beeper_core::demo::LEGACY_DEMO_TOKEN;
use beeper_core::store::{BeeperStore, StoreLock};
use beeper_core::testing::demo_config;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{timeout, Duration};

/// Starts a demo server, and returns its port and access token.
async fn server(name: &str) -> (u16, String) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let cfg = CentralConfig { port, ..demo_config(&format!("security-{name}")) };
    let store = StoreLock::shared(BeeperStore::from_config(cfg));
    let token = store.read().beeper_state.access_token.clone();
    tokio::spawn(serve_http(listener, store));
    (port, token)
}

/// Sends `request`, and returns all the bytes that the server writes until it closes the connection.
async fn text(port: u16, request: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut out = Vec::new();
    timeout(Duration::from_secs(10), stream.read_to_end(&mut out)).await.expect("the server closes").unwrap();
    String::from_utf8(out).expect("a UTF-8 response")
}

/// A request without a `Host` on HTTP/1.1 is invalid, and a `Host` that is neither a loopback name nor the
/// configured hostname is refused — the unknown names a DNS rebinding attack presents.
#[tokio::test]
async fn forged_hosts_are_refused() {
    let (port, _) = server("host").await;
    let get = |headers: &str, version: &str| format!("GET /v1/info {version}\r\n{headers}connection: close\r\n\r\n");
    let out = text(port, &get("", "HTTP/1.1")).await;
    assert!(out.starts_with("HTTP/1.1 400 Bad Request\r\n"), "a HTTP/1.1 request without a Host: {out}");
    let out = text(port, &get("host: evil.example.com\r\n", "HTTP/1.1")).await;
    assert!(out.starts_with("HTTP/1.1 403 Forbidden\r\n"), "a forged Host: {out}");
    let out = text(port, &get("", "HTTP/1.0")).await;
    assert!(out.starts_with("HTTP/1.1 200 OK\r\n"), "a HTTP/1.0 request without a Host: {out}");
    let out = text(port, &get("host: localhost\r\n", "HTTP/1.1")).await;
    assert!(out.starts_with("HTTP/1.1 200 OK\r\n"), "the loopback Host: {out}");
}

/// The setup routes of the sign-in flow refuse a forged `Origin`; the demo store is signed in, so a request that
/// passes the gate meets the signed-in refusal instead.
#[tokio::test]
async fn forged_origins_cannot_drive_the_setup_routes() {
    let (port, _) = server("origin-setup").await;
    let post = |origin: &str| {
        format!("POST /v1/app/setup/start HTTP/1.1\r\nhost: localhost:{port}\r\norigin: {origin}\r\ncontent-type: application/json\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{{}}")
    };
    let out = text(port, &post("http://evil.example.com")).await;
    assert!(out.starts_with("HTTP/1.1 403 Forbidden\r\n") && out.contains("Setup requests must be same-origin"), "{out}");
    let out = text(port, &post(&format!("http://localhost:{port}"))).await;
    assert!(out.starts_with("HTTP/1.1 409 Conflict\r\n") && out.contains("already signed in"), "a same-origin loopback request: {out}");
}

/// The OAuth routes refuse a forged `Origin`, and pass a request without one — Desktop's `isSameOriginRequest`
/// treats a missing `Origin` as same-origin, because only browsers send it.
#[tokio::test]
async fn forged_origins_cannot_drive_the_oauth_routes() {
    let (port, _) = server("origin-oauth").await;
    let post = |path: &str, origin: &str| {
        format!("POST {path} HTTP/1.1\r\nhost: localhost:{port}\r\norigin: {origin}\r\ncontent-type: application/json\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
    };
    for path in ["/oauth/register", "/oauth/token", "/oauth/introspect", "/oauth/revoke", "/oauth/authorize/callback", "/register"] {
        let out = text(port, &post(path, "http://evil.example.com")).await;
        assert!(out.starts_with("HTTP/1.1 403 Forbidden\r\n") && out.contains("This endpoint must be called same-origin"), "{path}: {out}");
        let out = text(port, &post(path, &format!("http://localhost:{port}"))).await;
        assert!(!out.starts_with("HTTP/1.1 403 Forbidden"), "a same-origin loopback request to {path}: {out}");
    }
    let out = text(port, "POST /oauth/register HTTP/1.1\r\nhost: localhost:{port}\r\ncontent-type: application/json\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").await;
    assert!(
        out.starts_with("HTTP/1.1 400 Bad Request\r\n") && out.contains("invalid_client_metadata"),
        "a request without an Origin: {out}"
    );
}

/// The demo store never accepts a globally known token, and its random token is valid only in its own store.
#[tokio::test]
async fn the_demo_token_is_unknown_and_scoped_to_its_store() {
    let (port_a, token_a) = server("token-a").await;
    let (port_b, token_b) = server("token-b").await;
    assert_ne!(token_a, token_b, "each demo store has its own random token");
    assert_ne!(token_a, LEGACY_DEMO_TOKEN, "the demo token is not the legacy sentinel");
    let get = |port: u16, token: &str| {
        let auth = if token.is_empty() { String::new() } else { format!("authorization: Bearer {token}\r\n") };
        format!("GET /v1/chats HTTP/1.1\r\nhost: localhost:{port}\r\n{auth}connection: close\r\n\r\n")
    };
    for token in ["", LEGACY_DEMO_TOKEN, "bp_tok_demo_deadbeef", token_b.as_str()] {
        let out = text(port_a, &get(port_a, token)).await;
        assert!(out.starts_with("HTTP/1.1 401 Unauthorized\r\n"), "the token {token:?} is refused: {out}");
    }
    let out = text(port_a, &get(port_a, &token_a)).await;
    assert!(out.starts_with("HTTP/1.1 200 OK\r\n"), "the store's own token: {out}");
    let out = text(port_b, &get(port_b, &token_b)).await;
    assert!(out.starts_with("HTTP/1.1 200 OK\r\n"), "the other store's own token: {out}");
}
