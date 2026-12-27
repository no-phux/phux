//! App lifetime against the live demo server: establishment, retention, teardown.

use super::*;

#[wasm_bindgen_test]
async fn dropping_polled_establishment_disposes_app_and_transport() {
    let ws = open_websocket().await;
    let vt = Vt::load().await.unwrap();
    let tx = crate::client::WireTx::new(ws.clone());
    let (app, _ready) = crate::client::build_app(&vt, tx, test_canvas(), 80, 24, false).unwrap();
    let weak = Rc::downgrade(&app);

    let mut establishment = Box::pin(async move {
        let _guard = crate::client::AppEstablishment::new(app);
        futures_util::future::pending::<()>().await;
    });
    futures_util::future::poll_fn(|cx| {
        assert!(establishment.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;
    drop(establishment);

    for _ in 0..20 {
        if ws.ready_state() != WebSocket::OPEN {
            break;
        }
        TimeoutFuture::new(10).await;
    }
    assert_ne!(ws.ready_state(), WebSocket::OPEN, "transport was closed");
    assert!(weak.upgrade().is_none(), "establishment App was released");
}

#[wasm_bindgen_test]
async fn exported_start_retains_live_client_until_transport_failure() {
    let document = web_sys::window().unwrap().document().unwrap();
    let canvas = test_canvas();
    canvas.set_id("phux-start-retention-test");
    document.body().unwrap().append_child(&canvas).unwrap();

    crate::start(
        TEST_WS_URL.to_owned(),
        "phux-start-retention-test".to_owned(),
        80,
        24,
    )
    .await
    .unwrap();
    let app = crate::client::RETAINED_APP_FOR_TEST
        .with(|retained| retained.borrow().as_ref().and_then(Weak::upgrade))
        .expect("exported start retained its live App");
    assert!(!app.borrow().session.is_failed());

    crate::client::close_with_transport_error(&app, "test cleanup");
    drop(app);
    assert!(
        crate::client::RETAINED_APP_FOR_TEST
            .with(|retained| retained.borrow().as_ref().and_then(Weak::upgrade))
            .is_none()
    );
    canvas.remove();
}

/// A protocol-major refusal stops the client for good: the canvas says
/// why, and the armed reconnect is dropped instead of redialing.
#[wasm_bindgen_test]
async fn a_version_refusal_marks_the_canvas_and_never_redials() {
    let ws = open_websocket().await;
    let vt = Vt::load().await.unwrap();
    let tx = crate::client::WireTx::new(ws);
    let canvas = test_canvas();
    let (app, _ready) = crate::client::build_app(&vt, tx, canvas.clone(), 80, 24, false).unwrap();
    // A redial to a closed port would fail and mark `disconnected`.
    app.borrow()
        .reconnect
        .replace(Some(crate::client::ReconnectConfig {
            ws_url: "ws://127.0.0.1:9/".to_owned(),
            token: None,
            session: None,
            canvas: canvas.clone(),
            cols: 80,
            rows: 24,
            input_delivery: app.borrow().session.input_delivery_state(),
            live: crate::client::LiveClient::default(),
        }));
    let refusal = FrameKind::Error {
        request_id: None,
        code: phux_protocol::wire::frame::ErrorCode::VersionIncompatible,
        message: "client protocol 9.0 is not supported".to_owned(),
    };
    assert_eq!(
        crate::client::handle_frame(&app, refusal),
        ReceiveFlow::Stop
    );
    assert!(app.borrow().session.is_refused());
    assert!(
        app.borrow().reconnect.borrow().is_none(),
        "reconnect dropped"
    );
    TimeoutFuture::new(600).await;
    assert_eq!(
        canvas
            .get_attribute(crate::client::CONNECTION_ATTRIBUTE)
            .as_deref(),
        Some("incompatible"),
        "no redial replaced the verdict"
    );
    let reason = canvas
        .get_attribute(crate::client::ERROR_ATTRIBUTE)
        .unwrap_or_default();
    assert!(reason.contains("client protocol 9.0"), "{reason}");
    assert!(crate::session::is_version_refusal(&reason), "{reason}");
}

/// A revoked or expired link ends the page for good: the server's goodbye
/// (`ERROR`, then `DETACHED` with the reason) drops the armed reconnect
/// instead of redialing into a 401 forever.
#[wasm_bindgen_test]
async fn a_revoked_link_stops_redialing_and_says_so() {
    use phux_protocol::wire::frame::{DetachReason, ErrorCode};
    let ws = open_websocket().await;
    let vt = Vt::load().await.unwrap();
    let tx = crate::client::WireTx::new(ws);
    let canvas = test_canvas();
    let (app, _ready) = crate::client::build_app(&vt, tx, canvas.clone(), 80, 24, false).unwrap();
    app.borrow()
        .reconnect
        .replace(Some(crate::client::ReconnectConfig {
            ws_url: "ws://127.0.0.1:9/".to_owned(),
            token: None,
            session: None,
            canvas: canvas.clone(),
            cols: 80,
            rows: 24,
            input_delivery: app.borrow().session.input_delivery_state(),
            live: crate::client::LiveClient::default(),
        }));
    let _ = crate::client::handle_frame(
        &app,
        FrameKind::Error {
            request_id: None,
            code: ErrorCode::PermissionDenied,
            message: "authorization revoked".to_owned(),
        },
    );
    let ended = FrameKind::Detached {
        reason: Some(DetachReason::AuthorizationRevoked),
        message: "authorization revoked".to_owned(),
    };
    assert_eq!(crate::client::handle_frame(&app, ended), ReceiveFlow::Stop);
    assert!(app.borrow().session.is_refused());
    assert!(
        app.borrow().reconnect.borrow().is_none(),
        "reconnect dropped"
    );
    let reason = canvas
        .get_attribute(crate::client::ERROR_ATTRIBUTE)
        .unwrap_or_default();
    assert!(reason.contains("revoked"), "{reason}");
}

#[wasm_bindgen_test]
async fn closed_ws_send_and_repeated_reconnect_teardown_release_every_app() {
    let ws = closed_websocket().await;
    let vt = Vt::load().await.unwrap();
    let document = web_sys::window().unwrap().document().unwrap();
    for _ in 0..8 {
        let tx = crate::client::WireTx::new(ws.clone());
        let (app, _ready) =
            crate::client::build_app(&vt, tx, test_canvas(), 80, 24, false).unwrap();
        crate::client::install_websocket_handlers(&app, &ws);
        crate::client::install_input(&app).unwrap();
        crate::client::install_cursor_blink(&app).unwrap();
        app.borrow().self_owner.replace(Some(Rc::clone(&app)));
        let weak = Rc::downgrade(&app);

        crate::client::send_handshake(&app);
        assert!(app.borrow().session.is_failed());
        assert!(app.borrow().self_owner.borrow().is_none());
        assert_eq!(
            app.borrow()
                .canvas
                .get_attribute(crate::client::CONNECTION_ATTRIBUTE)
                .as_deref(),
            Some("disconnected"),
            "a failed connection is marked on its canvas"
        );
        {
            let app = app.borrow();
            let bindings = app.bindings.borrow();
            assert!(bindings.websocket.is_none());
            assert!(bindings.input.is_none());
            assert!(bindings.blink.is_none());
            assert!(bindings.bootstrap_expiry.is_none());
        }
        document
            .dispatch_event(&web_sys::KeyboardEvent::new("keydown").unwrap())
            .unwrap();
        drop(app);
        assert!(weak.upgrade().is_none(), "failed App must be released");
    }
}

#[wasm_bindgen_test]
async fn paint_requests_share_one_animation_frame_and_teardown_cancels_it() {
    let ws = open_websocket().await;
    let vt = Vt::load().await.unwrap();
    let tx = crate::client::WireTx::new(ws);
    let (app, _ready) = crate::client::build_app(&vt, tx, test_canvas(), 80, 24, false).unwrap();
    let pending = |app: &Rc<std::cell::RefCell<crate::client::App>>| {
        app.borrow()
            .bindings
            .borrow()
            .frame
            .as_ref()
            .and_then(|frame| frame.pending.get())
    };

    app.borrow().request_paint();
    let first = pending(&app).expect("a paint is scheduled");
    for _ in 0..100 {
        app.borrow().request_paint();
    }
    assert_eq!(pending(&app), Some(first), "a burst shares one frame");
    for _ in 0..50 {
        if pending(&app).is_none() {
            break;
        }
        TimeoutFuture::new(10).await;
    }
    assert_eq!(pending(&app), None, "the frame ran and cleared its request");

    app.borrow().request_paint();
    assert!(pending(&app).is_some());
    app.borrow_mut().dispose();
    assert!(
        app.borrow().bindings.borrow().frame.is_none(),
        "teardown cancels the pending frame"
    );
}

/// The DOM paste handler must not tear its own connection down: an
/// unsupervised `Client` disposes on drop, so a handler that wrapped the
/// app in a temporary one closed the socket and stranded the paste.
#[wasm_bindgen_test]
async fn a_clipboard_paste_keeps_its_unsupervised_connection_open() {
    let ws = open_websocket().await;
    let vt = Vt::load().await.unwrap();
    let canvas = test_canvas();
    let tx = crate::client::WireTx::new(ws.clone());
    let (app, _ready) = crate::client::build_app(&vt, tx, canvas.clone(), 80, 24, false).unwrap();
    for mut frame in attached_frames(1, b"ready") {
        if let FrameKind::HelloOk {
            server_id,
            server_caps,
            ..
        } = &mut frame
        {
            *server_id = vec![7; 16];
            server_caps.features = phux_protocol::caps::ServerFeatureSet::with(&[
                phux_protocol::caps::ServerFeature::AcknowledgedInput,
            ]);
        }
        assert!(app.borrow_mut().session.on_frame(frame).fatal.is_none());
    }
    let clipboard = web_sys::DataTransfer::new().unwrap();
    clipboard.set_data("text/plain", "pasted").unwrap();
    let init = web_sys::ClipboardEventInit::new();
    init.set_clipboard_data(Some(&clipboard));
    init.set_cancelable(true);
    let paste = web_sys::ClipboardEvent::new_with_event_init_dict("paste", &init).unwrap();
    let surface = web_sys::window()
        .unwrap()
        .document()
        .unwrap()
        .create_element("textarea")
        .unwrap()
        .dyn_into()
        .unwrap();
    crate::client::keyboard::on_paste(&app, &paste, &surface);

    assert!(paste.default_prevented(), "the client consumed the paste");
    assert_eq!(
        canvas.get_attribute("data-phux-input-status").as_deref(),
        Some("awaiting-receipt")
    );
    assert_eq!(
        ws.ready_state(),
        WebSocket::OPEN,
        "the paste closed its socket"
    );
    assert!(!app.borrow().session.is_failed());
    assert!(
        app.borrow().session.take_input_reports().is_empty(),
        "nothing settled: the attempt is in flight, not stranded"
    );
    app.borrow_mut().dispose();
}
