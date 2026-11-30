mod lifetime;

use std::cell::Cell;
use std::future::Future as _;
use std::rc::{Rc, Weak};
use std::task::Poll;

use super::{
    FallbackToken, FrameBuffer, MAX_OUTBOUND_BYTES, OutboundQueue, ReceiveFlow, WebTransportExit,
    authenticated_websocket_protocols, await_js_promise_with_deadline,
    fallback_token_from_webtransport_url, poisoned_framing_flow, webtransport_eof_exit,
    webtransport_exit_flow,
};
use futures_channel::oneshot;
use gloo_timers::future::TimeoutFuture;
use phux_protocol::caps::ServerCapabilities;
use phux_protocol::ids::{ResourceId, SessionId, WindowId};
use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};
use phux_protocol::wire::frame::{FrameKind, MAX_FRAME_LEN};
use phux_protocol::wire::info::{ResourceInfo, SessionSnapshot};
use phux_vt_web::Vt;
use phux_wire_fixtures::{HelloOk, attached, bootstrap_frames, output};
use wasm_bindgen::JsCast as _;
use wasm_bindgen::{JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{HtmlCanvasElement, WebSocket};

wasm_bindgen_test_configure!(run_in_browser);

/// The live `ws_demo_server` the browser lane starts (a fixed default
/// for running these by hand).
const TEST_WS_URL: &str = match option_env!("PHUX_TEST_WS_URL") {
    Some(url) => url,
    None => "ws://127.0.0.1:47654/",
};

#[wasm_bindgen_test]
async fn renderer_host_picker_is_absent_for_demo_but_preserved_for_native_sessions() {
    let vt = Vt::load().await.unwrap();
    let document = web_sys::window().unwrap().document().unwrap();
    for (synthesized_only, backend) in [(true, "native"), (false, "native"), (false, "edge")] {
        let parent = document.create_element("div").unwrap();
        let canvas = test_canvas();
        parent.append_child(&canvas).unwrap();
        // No live server: the picker must not perform discovery during install.
        let ws = WebSocket::new("ws://127.0.0.1:1/").unwrap();
        let tx = super::WireTx::Ws(super::WsTx::new(ws));
        let (app, _ready) =
            super::build_app(&vt, tx, canvas.clone(), 80, 24, synthesized_only).unwrap();
        let preamble = js_sys::JSON::parse(&format!("{{\"backend\":\"{backend}\"}}")).unwrap();
        app.borrow_mut().configure_hosted_backend(&preamble);
        super::path_picker::install(&app).unwrap();
        assert_eq!(
            parent
                .query_selector("#phux-path-picker")
                .unwrap()
                .is_none(),
            synthesized_only || backend == "edge"
        );
        assert!(!app.borrow().session.path_pending());
        assert!(canvas.has_attribute("data-phux-cell-width"));
        assert!(canvas.has_attribute("data-phux-cell-height"));
        app.borrow_mut().dispose();
        assert!(
            parent
                .query_selector("#phux-path-picker")
                .unwrap()
                .is_none()
        );
    }
}

fn startup_frames(app: &mut super::App) -> Vec<Vec<u8>> {
    let mut sent = app.session.handshake();
    let mut inbound = FrameBuffer::new();
    inbound.push(&attached_chunk(b"ready"));
    while let Some(bytes) = inbound.next_frame() {
        let (frame, _) = FrameKind::decode(&bytes).unwrap();
        let outcome = app.session.on_frame(frame);
        assert!(outcome.fatal.is_none());
        sent.extend(outcome.send);
    }
    sent
}

#[wasm_bindgen_test]
async fn hosted_edge_policy_omits_only_event_registrations_without_changing_hello() {
    let vt = Vt::load().await.unwrap();
    let subscribe_type = phux_protocol::wire::frame::TYPE_SUBSCRIBE_EVENTS;
    for backend in ["edge", "native", "unknown"] {
        let ws = WebSocket::new("ws://127.0.0.1:1/").unwrap();
        let tx = super::WireTx::Ws(super::WsTx::new(ws));
        let (app, _ready) = super::build_app(&vt, tx, test_canvas(), 80, 24, false).unwrap();
        let mut app = app.borrow_mut();
        let hello = app.session.handshake();
        let preamble = js_sys::JSON::parse(&format!("{{\"backend\":\"{backend}\"}}")).unwrap();
        app.configure_hosted_backend(&preamble);
        assert_eq!(
            app.session.handshake(),
            hello,
            "native codec capabilities are unchanged"
        );
        let all = startup_frames(&mut app);
        let registrations: Vec<_> = all
            .iter()
            .filter(|frame| frame[4] == subscribe_type)
            .collect();
        assert_eq!(
            registrations.len(),
            2,
            "pre-attach and post-ready kernel subscriptions"
        );
        let sent: Vec<_> = all
            .iter()
            .filter(|frame| app.permits_outbound(frame))
            .collect();
        let expected: Vec<_> = all
            .iter()
            .filter(|frame| backend != "edge" || frame[4] != subscribe_type)
            .collect();
        assert_eq!(sent, expected, "no other operation is suppressed");
        assert_eq!(app.host_paths_enabled, backend != "edge");
        assert_eq!(
            app.send(vec![registrations[0].clone()]).is_ok(),
            backend == "edge",
            "edge never transmits the unsupported request; native still uses its transport"
        );
        let error = app.session.on_frame(FrameKind::Error {
            request_id: None,
            code: phux_protocol::wire::frame::ErrorCode::UnknownMessageType,
            message: "genuine operation refusal".to_owned(),
        });
        assert!(error.panes, "inbound errors are still published");
        assert_eq!(app.session.pane_error(), Some("genuine operation refusal"));
        app.dispose();
    }
}

#[wasm_bindgen_test]
fn poisoned_framing_stops_pump_and_invokes_close() {
    for length in [0, MAX_FRAME_LEN + 1] {
        let mut frames = FrameBuffer::new();
        frames.push(&length.to_be_bytes());
        assert!(frames.next_frame().is_none());

        let mut closed = false;
        let flow = poisoned_framing_flow(&frames, |_| closed = true);
        assert_eq!(flow, ReceiveFlow::Stop);
        assert!(closed, "poisoned framing must close its retained transport");
    }
}

#[wasm_bindgen_test]
async fn every_webtransport_pump_exit_closes_and_disables_the_session() {
    let vt = Vt::load().await.expect("load engine");
    let mut partial = FrameBuffer::new();
    partial.push(&[0, 0, 0, 3, 0xaa]);
    let empty = FrameBuffer::new();
    let exits = [
        webtransport_eof_exit(&empty),
        webtransport_eof_exit(&partial),
        WebTransportExit::ReadError("read rejected"),
        WebTransportExit::MissingValue,
    ];
    assert_eq!(exits[0], WebTransportExit::CleanEof);
    assert_eq!(exits[1], WebTransportExit::PartialEof);

    for exit in exits {
        let mut session = crate::Connection::new(&vt, 80, 24);
        for frame in attached_frames(1, b"ready") {
            assert!(session.on_frame(frame).fatal.is_none());
        }
        let key = KeyEvent {
            action: KeyAction::Press,
            key: PhysicalKey::A,
            mods: ModSet::empty(),
            consumed_mods: ModSet::empty(),
            composing: false,
            text: Some("a".to_owned()),
            unshifted_codepoint: Some(u32::from(b'a')),
        };
        assert!(session.key_frame(key.clone()).is_some());

        let mut retained_transport_closed = false;
        let flow = webtransport_exit_flow(exit, |message, _protocol| {
            retained_transport_closed = true;
            session.fail_protocol(message);
        });
        assert_eq!(flow, ReceiveFlow::Stop);
        assert!(retained_transport_closed);
        assert!(session.is_failed());
        assert!(session.key_frame(key).is_none());

        let after_exit = session.on_frame(output(&ResourceId::new(1), 1, b"ignored"));
        assert!(after_exit.send.is_empty());
        assert!(!after_exit.render);
    }
}

#[wasm_bindgen_test]
fn outbound_queue_is_ordered_and_byte_bounded() {
    let mut queue = OutboundQueue::default();
    queue.push(b"first").unwrap();
    queue.push(b"second").unwrap();
    assert_eq!(queue.bytes, 11);
    assert_eq!(queue.pop().as_deref(), Some(b"first".as_slice()));
    assert_eq!(queue.bytes, 11, "in-flight bytes remain budgeted");
    queue.complete(5);
    assert_eq!(queue.pop().as_deref(), Some(b"second".as_slice()));
    queue.complete(6);
    assert_eq!(queue.bytes, 0);

    queue.push(&vec![0; MAX_OUTBOUND_BYTES]).unwrap();
    assert!(queue.push(&[1]).is_err());
    queue.clear();
    assert_eq!(queue.bytes, 0);
    assert!(queue.frames.is_empty());
}

#[wasm_bindgen_test]
fn fallback_token_carrier_is_strict_and_fragment_free() {
    for (url, token) in [
        (
            "https://host/session?x=1&token=00aF#ignored",
            FallbackToken::Valid("00aF"),
        ),
        ("https://host/session?token=secret", FallbackToken::Invalid),
        ("https://host/session#token=00", FallbackToken::Missing),
        (
            "https://host/session?token=00&token=00",
            FallbackToken::Invalid,
        ),
        (
            "https://host/session?token=00&token",
            FallbackToken::Invalid,
        ),
    ] {
        assert_eq!(fallback_token_from_webtransport_url(url), token, "{url}");
    }
    assert_eq!(
        authenticated_websocket_protocols("00aF"),
        ["phux.v1", "phux.bearer.00aF"]
    );
}

#[wasm_bindgen_test]
async fn unavailable_transport_promise_has_a_bounded_outcome() {
    let pending = js_sys::Promise::new(&mut |_, _| {});
    let result = await_js_promise_with_deadline(pending, "blackholed transport", 1).await;
    assert!(result.is_err());
}

#[wasm_bindgen_test]
async fn cancellation_drops_a_pending_writer_promise() {
    let pending = js_sys::Promise::new(&mut |_, _| {});
    let (cancel_tx, cancel_rx) = oneshot::channel();
    cancel_tx.send(()).unwrap();
    let outcome = super::await_or_cancel(pending, cancel_rx).await;
    assert!(matches!(outcome, super::PromiseOutcome::Cancelled));
}

/// How long a test WebSocket to the demo server may take to open. Chrome
/// delays a page's next WebSocket by a random 1 to 5 s once it has seen 16
/// times as many failed ones as successful ones (`WebSocketPerProcessThrottler`
/// in its network service), and many fixtures here dial the refused
/// `ws://127.0.0.1:1/` on purpose. The test order follows the wasm module's
/// export order, which any change to a linked crate can reshuffle, so the
/// first live socket may come after 16 refused ones and wait that long.
const OPEN_DEADLINE_MS: u32 = 10_000;
const OPEN_POLL_MS: u32 = 10;

async fn open_websocket() -> WebSocket {
    let ws = WebSocket::new(TEST_WS_URL).expect("create test WebSocket");
    for _ in 0..OPEN_DEADLINE_MS / OPEN_POLL_MS {
        match ws.ready_state() {
            WebSocket::OPEN => return ws,
            WebSocket::CLOSING | WebSocket::CLOSED => {
                panic!("the demo server refused or closed the test WebSocket")
            }
            _ => TimeoutFuture::new(OPEN_POLL_MS).await,
        }
    }
    panic!("test WebSocket did not open within {OPEN_DEADLINE_MS} ms");
}

async fn closed_websocket() -> WebSocket {
    let ws = open_websocket().await;
    ws.close().expect("close test WebSocket");
    for _ in 0..200 {
        if ws.ready_state() == WebSocket::CLOSED {
            return ws;
        }
        TimeoutFuture::new(10).await;
    }
    panic!("test WebSocket did not close");
}

fn test_canvas() -> HtmlCanvasElement {
    web_sys::window()
        .unwrap()
        .document()
        .unwrap()
        .create_element("canvas")
        .unwrap()
        .dyn_into()
        .unwrap()
}

#[wasm_bindgen_test]
async fn malformed_token_fails_closed_before_an_available_ws_fallback() {
    let result = super::run_with_fallback(
        "https://127.0.0.1:9/session?token=not-hex",
        TEST_WS_URL,
        test_canvas(),
        80,
        24,
    )
    .await;
    assert!(result.is_err());
}

/// Frames that take a fresh session through HELLO_OK to ATTACH_READY with
/// `count` raw-profile 80x24 terminals `@1..`, each bootstrapped to `payload`.
pub(super) fn attached_frames(count: u32, payload: &'static [u8]) -> Vec<FrameKind> {
    let ids = (1..=count).map(ResourceId::new);
    let resources = ids
        .clone()
        .map(|id| ResourceInfo::new(id, WindowId::new(1), 80, 24))
        .collect();
    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::new(1))
        .with_resources(resources);
    let mut frames = vec![
        HelloOk::new(Vec::new(), ServerCapabilities::new()).build(),
        attached(1, snapshot, 1),
    ];
    for (serial, terminal_id) in (1..).zip(ids) {
        frames.extend(bootstrap_frames(
            &terminal_id,
            [serial, serial],
            [80, 24],
            payload,
        ));
    }
    frames.push(FrameKind::AttachReady { attach_id: 1 });
    frames
}

/// [`attached_frames`] for one terminal, encoded as one transport chunk.
fn attached_chunk(payload: &'static [u8]) -> Vec<u8> {
    let mut chunk = bytes::BytesMut::new();
    for frame in attached_frames(1, payload) {
        frame.encode(&mut chunk);
    }
    chunk.to_vec()
}

#[wasm_bindgen_test]
async fn program_title_reaches_the_canvas_and_a_dom_event() {
    let ws = open_websocket().await;
    let vt = Vt::load().await.unwrap();
    let tx = super::WireTx::Ws(super::WsTx::new(ws));
    let canvas = test_canvas();
    let (app, _ready) = super::build_app(&vt, tx, canvas.clone(), 80, 24, false).unwrap();
    let seen = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let record = Rc::clone(&seen);
    let listener =
        Closure::<dyn FnMut(web_sys::CustomEvent)>::new(move |event: web_sys::CustomEvent| {
            record
                .borrow_mut()
                .push(event.detail().as_string().unwrap_or_default());
        });
    canvas
        .add_event_listener_with_callback(super::TITLE_EVENT, listener.as_ref().unchecked_ref())
        .unwrap();

    let chunk = attached_chunk(b"\x1b]2;vim README.md\x07prompt$ ");
    assert_eq!(
        super::process_webtransport_chunk(&app, &mut FrameBuffer::new(), &chunk),
        ReceiveFlow::Continue
    );
    app.borrow().paint();
    app.borrow().paint();
    assert_eq!(
        canvas.get_attribute(super::TITLE_ATTRIBUTE).as_deref(),
        Some("vim README.md")
    );
    assert_eq!(
        *seen.borrow(),
        ["vim README.md"],
        "one event per change, not per paint"
    );
    app.borrow_mut().dispose();
}

#[wasm_bindgen_test]
async fn ready_then_malformed_same_chunk_remains_failed() {
    let ws = open_websocket().await;
    let vt = Vt::load().await.unwrap();
    let tx = super::WireTx::Ws(super::WsTx::new(ws));
    let (app, ready) = super::build_app(&vt, tx, test_canvas(), 80, 24, false).unwrap();
    let mut chunk = attached_chunk(b"ready");
    chunk.extend_from_slice(&[0, 0, 0, 1, 0xff]);

    assert_eq!(
        super::process_webtransport_chunk(&app, &mut FrameBuffer::new(), &chunk),
        ReceiveFlow::Stop
    );
    super::await_protocol_ready(&app, ready, 100)
        .await
        .expect("ATTACH_READY signalled first");
    assert!(super::ensure_app_live(&app).is_err());
    assert!(app.borrow().session.is_failed());
    assert!(app.borrow().self_owner.borrow().is_none());
}

#[wasm_bindgen_test]
async fn actual_websocket_handoff_waits_for_receipt_and_lost_reply_is_unknown() {
    use phux_client_core::input_replay::InputSubmission;
    let socket = open_websocket().await;
    let vt = Vt::load().await.unwrap();
    let canvas = test_canvas();
    let (app, _ready) = super::build_app(
        &vt,
        super::WireTx::Ws(super::WsTx::new(socket.clone())),
        canvas.clone(),
        80,
        24,
        false,
    )
    .unwrap();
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
    let client = super::Client {
        app: Rc::clone(&app),
    };
    let submission = client
        .submit_user_paste("actual websocket handoff")
        .unwrap();
    let InputSubmission::AwaitingReceipt { delivery_id } = submission else {
        panic!("{submission:?}");
    };
    assert_eq!(
        canvas.get_attribute("data-phux-input-status").as_deref(),
        Some("awaiting-receipt")
    );
    assert_eq!(
        canvas
            .get_attribute("data-phux-input-delivery-id")
            .as_deref(),
        Some(delivery_id.to_string().as_str())
    );
    assert!(
        app.borrow().session.take_input_reports().is_empty(),
        "socket queue acceptance is not a server receipt"
    );
    socket.close().unwrap();
    app.borrow().session.stop_input_delivery(false);
    app.borrow().publish_input_reports();
    assert_eq!(
        canvas.get_attribute("data-phux-input-status").as_deref(),
        Some("unknown")
    );
    assert!(
        canvas
            .get_attribute("data-phux-input-notice")
            .unwrap()
            .contains("read the pane before retyping")
    );
    assert_eq!(
        canvas
            .get_attribute("data-phux-input-operation")
            .unwrap()
            .len(),
        32
    );
    client.close();
}
