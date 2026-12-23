//! The session picker in the DOM: hidden for a share link, a list that
//! switches on the same socket, and the page told the new session's name.

use super::*;
use phux_protocol::wire::frame::{CommandResult, CommandValue, DetachReason};
use phux_protocol::wire::info::SessionInfo;

const CONTROL: &[u8] =
    br#"{"principal":"phone","grant":[{"verbs":["input"],"selector":"global"}]}"#;
const SHARE_LINK: &[u8] =
    br#"{"principal":"share-link","grant":[{"verbs":["observe"],"selector":"session:K"}]}"#;

/// An app on a live socket with the picker mounted, past `HELLO_OK` and a
/// whoami naming `record`, attached to session 1 (`work`).
async fn picker_app(
    record: &[u8],
) -> (Rc<std::cell::RefCell<crate::client::App>>, web_sys::Element) {
    let ws = open_websocket().await;
    let vt = Vt::load().await.unwrap();
    let document = web_sys::window().unwrap().document().unwrap();
    let parent = document.create_element("div").unwrap();
    document.body().unwrap().append_child(&parent).unwrap();
    let canvas = test_canvas();
    parent.append_child(&canvas).unwrap();
    let (app, _ready) =
        crate::client::build_app(&vt, crate::client::WireTx::new(ws), canvas, 80, 24, false)
            .unwrap();
    crate::client::session_picker::install(&app).unwrap();
    let mut frames = attached_frames(1, b"work$");
    let hello = app.borrow_mut().session.on_frame(frames.remove(0));
    let Some(FrameKind::GetMetadata { request_id, .. }) = hello
        .send
        .last()
        .map(|frame| phux_wire_fixtures::decode_one(frame))
    else {
        panic!("HELLO_OK asks whoami last");
    };
    let whoami = FrameKind::MetadataValue {
        request_id,
        value: Some(record.to_vec()),
    };
    for frame in std::iter::once(whoami).chain(frames) {
        assert_eq!(
            crate::client::handle_frame(&app, frame),
            ReceiveFlow::Continue
        );
    }
    let picker = parent.query_selector("#phux-sessions").unwrap().unwrap();
    (app, picker)
}

fn click(root: &web_sys::Element, selector: &str) {
    root.query_selector(selector)
        .unwrap()
        .unwrap()
        .dyn_into::<web_sys::HtmlElement>()
        .unwrap()
        .click();
}

#[wasm_bindgen_test]
async fn a_share_link_gets_no_session_picker() {
    let (app, picker) = picker_app(SHARE_LINK).await;
    assert!(picker.has_attribute("hidden"));
    click(&picker, "button[data-action='toggle']");
    assert!(!app.borrow().session.session_list_pending());
    app.borrow_mut().dispose();
}

#[wasm_bindgen_test]
async fn the_session_picker_lists_sessions_and_switches_without_reloading() {
    let (app, picker) = picker_app(CONTROL).await;
    assert!(!picker.has_attribute("hidden"));
    click(&picker, "button[data-action='toggle']");
    assert!(
        !picker
            .query_selector(".phux-path-panel")
            .unwrap()
            .unwrap()
            .has_attribute("hidden")
    );
    // The toggle sent a list request; answer the latest one.
    let request = app.borrow_mut().session.session_list_request().unwrap();
    let FrameKind::Command { request_id, .. } = phux_wire_fixtures::decode_one(&request) else {
        panic!("expected GET_STATE");
    };
    let listed = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::new(1))
        .with_sessions(vec![
            SessionInfo::new(SessionId::new(1), "work"),
            SessionInfo::new(SessionId::new(2), "api"),
        ]);
    let reply = FrameKind::CommandResult {
        request_id,
        result: CommandResult::OkWith(CommandValue::State(listed)),
    };
    assert_eq!(
        crate::client::handle_frame(&app, reply),
        ReceiveFlow::Continue
    );
    let label = |id: &str| {
        let button = picker
            .query_selector(&format!("button[data-id='{id}']"))
            .unwrap()
            .unwrap();
        (button.text_content(), button.has_attribute("disabled"))
    };
    assert_eq!(label("1"), (Some("work (open)".to_owned()), true));
    assert_eq!(label("2"), (Some("api".to_owned()), false));

    let seen = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let record = Rc::clone(&seen);
    let listener =
        Closure::<dyn FnMut(web_sys::CustomEvent)>::new(move |event: web_sys::CustomEvent| {
            record
                .borrow_mut()
                .push(event.detail().as_string().unwrap_or_default());
        });
    let canvas = app.borrow().canvas.clone();
    canvas
        .add_event_listener_with_callback(
            crate::client::SESSION_EVENT,
            listener.as_ref().unchecked_ref(),
        )
        .unwrap();
    click(&picker, "button[data-id='2']");
    assert!(seen.borrow().is_empty(), "not until the server attaches it");
    assert!(
        picker
            .query_selector(".phux-path-panel")
            .unwrap()
            .unwrap()
            .has_attribute("hidden")
    );

    let detached = FrameKind::Detached {
        reason: Some(DetachReason::Requested),
        message: String::new(),
    };
    assert_eq!(
        crate::client::handle_frame(&app, detached),
        ReceiveFlow::Continue
    );
    let snapshot = SessionSnapshot::new(SessionId::new(2), WindowId::new(2), ResourceId::new(7))
        .with_resources(vec![ResourceInfo::new(
            ResourceId::new(7),
            WindowId::new(2),
            80,
            24,
        )]);
    let mut frames = vec![phux_wire_fixtures::attached(2, snapshot, 1)];
    frames.extend(bootstrap_frames(
        &ResourceId::new(7),
        [7, 7],
        [80, 24],
        b"api$",
    ));
    frames.push(FrameKind::AttachReady { attach_id: 2 });
    for frame in frames {
        assert_eq!(
            crate::client::handle_frame(&app, frame),
            ReceiveFlow::Continue
        );
    }
    assert_eq!(*seen.borrow(), ["api"], "the page learns the new session");
    let app_ref = app.borrow();
    assert_eq!(app_ref.session.attached_session(), Some(SessionId::new(2)));
    assert_eq!(
        app_ref.session.session_pin(),
        Some(&crate::session::SessionPin::Switched("api".to_owned())),
        "a redial follows the switch"
    );
    assert!(
        app_ref
            .session
            .grid()
            .cells
            .iter()
            .map(|c| c.ch)
            .collect::<String>()
            .starts_with("api$")
    );
    drop(app_ref);
    app.borrow_mut().dispose();
}
