use super::*;

#[tokio::test]
async fn anonymous_listener_refuses_browser_credentials_but_accepts_public_protocol() {
    let listener = WsListener::bind("127.0.0.1:0".parse().unwrap(), AllowedOrigins::default())
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let token = hex::encode(TEST_TOKEN);
    let (_, response) = refused_handshake(
        &listener,
        addr,
        browser_request(addr, &format!("phux.v1, phux.bearer.{token}")),
    )
    .await;
    assert_generic_unauthorized(response);

    let (_, identity, response) =
        exchange(&listener, addr, browser_request(addr, "phux.v1"), &[]).await;
    assert!(identity.credential.is_none());
    assert_eq!(response.headers()["sec-websocket-protocol"], "phux.v1");
}

/// A web page the user happens to visit cannot drive the anonymous
/// loopback listener: its handshake carries a foreign `Origin` and is
/// refused. Native clients (no `Origin`) and locally served pages still
/// connect, and an operator can name extra origins.
#[tokio::test]
async fn anonymous_listener_refuses_foreign_browser_origins() {
    let with_origin = |addr: SocketAddr, origin: &str| {
        let mut req = request(addr);
        req.headers_mut().insert("origin", origin.parse().unwrap());
        req
    };
    let listener = WsListener::bind("127.0.0.1:0".parse().unwrap(), AllowedOrigins::default())
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let (_, error) =
        refused_handshake(&listener, addr, with_origin(addr, "https://evil.example")).await;
    let WebSocketError::Http(response) = error else {
        panic!("expected an HTTP refusal");
    };
    assert_eq!(
        response.status(),
        tokio_tungstenite::tungstenite::http::StatusCode::FORBIDDEN
    );
    exchange(
        &listener,
        addr,
        with_origin(addr, "http://localhost:8080"),
        &[],
    )
    .await;
    exchange(&listener, addr, request(addr), &[]).await;

    let fronted = WsListener::bind(
        "127.0.0.1:0".parse().unwrap(),
        AllowedOrigins::parse(Some("https://phux.sh")),
    )
    .await
    .unwrap();
    let addr = fronted.local_addr().unwrap();
    exchange(&fronted, addr, with_origin(addr, "https://phux.sh"), &[]).await;
}

/// A machine policy's `websocket-origins = []`: no web page connects, not
/// even a loopback one or one `PHUX_WS_ALLOWED_ORIGINS` names, on the
/// anonymous listener or a token-gated one. Native clients still connect.
#[tokio::test]
async fn a_pinned_empty_origin_list_refuses_every_web_page_but_not_native_clients() {
    let with_origin = |mut req: Request, origin: &str| {
        req.headers_mut().insert("origin", origin.parse().unwrap());
        req
    };
    let forbidden = |error: WebSocketError| {
        let WebSocketError::Http(response) = error else {
            panic!("expected an HTTP refusal");
        };
        assert_eq!(
            response.status(),
            tokio_tungstenite::tungstenite::http::StatusCode::FORBIDDEN
        );
    };
    let env = crate::runtime::ServerEnv {
        ws_allowed_origins: Some("https://phux.sh".to_owned()),
        ws_origins_pinned: Some(Vec::new()),
        ..crate::runtime::ServerEnv::default()
    };
    let listener = WsListener::bind(
        "127.0.0.1:0".parse().unwrap(),
        AllowedOrigins::for_env(&env),
    )
    .await
    .unwrap();
    let addr = listener.local_addr().unwrap();
    for origin in ["http://localhost:8080", "https://phux.sh"] {
        let (_, error) =
            refused_handshake(&listener, addr, with_origin(request(addr), origin)).await;
        forbidden(error);
    }
    exchange(&listener, addr, request(addr), &[]).await;

    let (listener, addr, token, _store) = token_listener().await;
    let listener =
        listener.with_origins(AllowedOrigins::pinned(&["https://ok.example".to_owned()]));
    let (_, error) = refused_handshake(
        &listener,
        addr,
        with_origin(bearer_request(addr, &token), "http://localhost"),
    )
    .await;
    forbidden(error);
    exchange(
        &listener,
        addr,
        with_origin(bearer_request(addr, &token), "https://ok.example"),
        &[],
    )
    .await;
    exchange(&listener, addr, bearer_request(addr, &token), &[]).await;
}

#[test]
fn origin_policy_parses_lists_wildcards_and_loopback_forms() {
    let policy = AllowedOrigins::parse(Some(" https://a.example/ , https://B.example"));
    assert!(policy.admits("https://a.example"));
    assert!(policy.admits("https://b.example"));
    assert!(!policy.admits("https://c.example"));
    assert!(AllowedOrigins::parse(Some("*")).admits("https://c.example"));
    let loopback = AllowedOrigins::default();
    for admitted in [
        "http://localhost",
        "http://127.0.0.2:9",
        "https://[::1]:443",
    ] {
        assert!(loopback.admits(admitted), "{admitted}");
    }
    for refused in [
        "null",
        "file://",
        "http://localhost.evil.example",
        "http://evil.example#@127.0.0.1",
        "http://[::1].evil.example",
        "ws://127.0.0.1",
    ] {
        assert!(!loopback.admits(refused), "{refused}");
    }
}
