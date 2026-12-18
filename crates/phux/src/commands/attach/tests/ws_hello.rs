use super::*;
use phux_protocol::wire::frame::{ErrorCode, FrameKind};

#[tokio::test]
async fn reconnect_preserves_initial_tui_hello_and_reuses_the_connection() {
    // Production attach starts an update check. Opt out in an isolated
    // process without changing the environment of concurrent tests.
    if std::env::var_os("PHUX_NO_UPDATE_CHECK").is_none_or(|v| v.is_empty()) {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap()])
            .env("PHUX_NO_UPDATE_CHECK", "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&child.stdout);
        assert!(
            child.status.success() && stdout.contains("1 passed"),
            "{child:?}"
        );
        return;
    }

    tokio::time::timeout(Duration::from_secs(5), check_reconnect())
        .await
        .unwrap();
}

async fn check_reconnect() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dial = Dial::Ws(WsDial {
        url: format!("ws://{}", listener.local_addr().unwrap()),
        token: None,
        trust: CertTrust::SkipVerify,
        tls_server_name: None,
        identity: None,
    });
    let mut offers = Vec::new();
    // Keep accepting until the client returns, so a fourth dial cannot
    // masquerade as a terminal refusal from a closed listener.
    tokio::select! {
        biased;
        () = refuse_attaches(listener, &mut offers) => panic!("unexpected fourth dial"),
        () = try_default(&dial) => {}
    }
    assert_eq!(offers.len(), 3);
    assert_eq!(
        offers[0], offers[1],
        "fallback changed the TUI HELLO contract"
    );
    assert_eq!(
        offers[0], offers[2],
        "reconnect changed the TUI HELLO contract"
    );
}

async fn try_default(dial: &Dial) {
    let mut config = phux_config::Config::default();
    "home".clone_into(&mut config.defaults.session_name_template);
    let (target, fallback) = home::remote_target(None, Ok(config));
    let attempt = AttachAttempt {
        dial,
        target: &target,
        predict_cfg: PredictiveConfig::disabled(),
        default_name: fallback.as_deref(),
        recorder: None,
        input_replay: None,
    };
    let initial = phux_tui::attach::connect_for_attach(dial).await.unwrap();
    let result = attempt
        .run(Some(Box::new(initial)), Some(Notice::info("connected")))
        .await;
    assert!(
        matches!(&result, Err(AttachError::Refused(message)) if message == "no home"),
        "{result:?}"
    );
    let ReconnectOutcome::Connectable(Some(resumed)) =
        wait_until_connectable(dial, with_deadline(Duration::from_secs(2))).await
    else {
        panic!("remote reconnect did not retain its negotiated connection");
    };
    let result = attempt
        .run(Some(resumed), Some(Notice::info("reconnected")))
        .await;
    assert!(
        matches!(&result, Err(AttachError::IncompatibleProtocol(message)) if message == "old server"),
        "{result:?}"
    );
}

async fn refuse_attaches(listener: tokio::net::TcpListener, offers: &mut Vec<FrameKind>) {
    use futures_util::{SinkExt, StreamExt};
    use phux_protocol::caps::{
        BootstrapCapabilities, ServerCapabilities, ServerFeatureExt, ServerFeatureExtSet,
        select_bootstrap_profile,
    };
    use tokio_tungstenite::tungstenite::Message;

    for (target, code, reason) in [
        (AttachTarget::Last, ErrorCode::SessionNotFound, "no last"),
        (
            AttachTarget::ByName("home".into()),
            ErrorCode::SessionNotFound,
            "no home",
        ),
        (
            AttachTarget::Last,
            ErrorCode::VersionIncompatible,
            "old server",
        ),
    ] {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        let message = socket.next().await.unwrap().unwrap();
        let (hello, _) = FrameKind::decode(&message.into_data()).unwrap();
        let FrameKind::Hello { client_caps, .. } = &hello else {
            panic!("first protocol frame must be HELLO");
        };
        let (selected_profile, bootstrap_limits) =
            select_bootstrap_profile(client_caps, &BootstrapCapabilities::new()).unwrap();
        let mut bytes = bytes::BytesMut::new();
        FrameKind::HelloOk {
            protocol_major: phux_protocol::PROTOCOL_VERSION.major,
            protocol_minor: phux_protocol::PROTOCOL_VERSION.minor,
            protocol_patch: phux_protocol::PROTOCOL_VERSION.patch,
            server_caps: ServerCapabilities::new()
                .with_features_ext(ServerFeatureExtSet::with(&[ServerFeatureExt::Organization])),
            server_id: Vec::new(),
            selected_profile: Some(selected_profile),
            bootstrap_limits,
        }
        .encode(&mut bytes);
        socket.send(Message::Binary(bytes.freeze())).await.unwrap();
        offers.push(hello);
        let message = socket.next().await.unwrap().unwrap();
        let FrameKind::Attach { target: actual, .. } =
            FrameKind::decode(&message.into_data()).unwrap().0
        else {
            panic!("expected ATTACH on the negotiated connection");
        };
        assert_eq!(actual, target);
        let mut bytes = bytes::BytesMut::new();
        FrameKind::Error {
            request_id: None,
            code,
            message: reason.into(),
        }
        .encode(&mut bytes);
        socket.send(Message::Binary(bytes.freeze())).await.unwrap();
    }
    let _ = listener.accept().await.unwrap();
}
