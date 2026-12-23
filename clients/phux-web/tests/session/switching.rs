//! `?session=`, switching sessions on one connection, and share links.

use phux_protocol::wire::frame::DetachReason;

use super::*;

const CONTROL: &[u8] =
    br#"{"principal":"phone","grant":[{"verbs":["observe","input"],"selector":"global"}]}"#;
const SHARE_LINK: &[u8] = br#"{"principal":"share-link","grant":[{"verbs":["inventory","observe"],"selector":"session:K"}]}"#;

fn organization_caps() -> ServerCapabilities {
    ServerCapabilities::new()
        .with_features_ext(ServerFeatureExtSet::with(&[ServerFeatureExt::Organization]))
}

fn session_key(byte: u8) -> SessionKey {
    SessionKey::new([byte; 16]).expect("non-zero key")
}

/// `work` (id 1, the most recent) and `api` (id 2).
fn sessions() -> Vec<SessionInfo> {
    vec![
        SessionInfo::new(SessionId::new(1), "work")
            .with_key(Some(session_key(1)))
            .with_created_at_unix_secs(20),
        SessionInfo::new(SessionId::new(2), "api")
            .with_key(Some(session_key(2)))
            .with_created_at_unix_secs(10),
    ]
}

fn attach_of(frame: &[u8]) -> (u32, AttachTarget) {
    match decode_one(frame) {
        FrameKind::Attach {
            attach_id, target, ..
        } => (attach_id, target),
        other => panic!("expected ATTACH, got {other:?}"),
    }
}

/// A connection to an organization server that asked for `wanted`, and the
/// `GET_STATE` it sent in place of the Intake read.
async fn asking_for(wanted: &str) -> (Connection, u32) {
    let vt = Vt::load().await.expect("load engine");
    let mut session = Connection::new(&vt, 20, 3);
    session.request_session(Some(wanted.to_owned()));
    let hello = session.on_frame(hello_with(organization_caps()));
    (session, state_request(&hello.send[1]))
}

/// `terminal` bootstrapped to `text` under attach `attach_id` of `id`.
fn attach_session(
    session: &mut Connection,
    attach_id: u32,
    id: u32,
    terminal: u32,
    text: &'static [u8],
) {
    let terminal = ResourceId::local(terminal);
    let snapshot = SessionSnapshot::new(SessionId::new(id), WindowId::new(id), terminal.clone())
        .with_resources(vec![ResourceInfo::new(
            terminal.clone(),
            WindowId::new(id),
            20,
            3,
        )]);
    assert!(
        session
            .on_frame(attached_frame(attach_id, snapshot, 1))
            .fatal
            .is_none()
    );
    Gen::on(terminal, u64::from(attach_id)).publish(session, RAW, (20, 3), text);
    let ready = session.on_frame(FrameKind::AttachReady { attach_id });
    assert!(ready.fatal.is_none(), "{:?}", ready.fatal);
}

/// A connection whose whoami named `record`, attached to `work` (terminal
/// @101) as the most recent session.
async fn attached_to_work(record: &[u8]) -> Connection {
    let vt = Vt::load().await.expect("load engine");
    let mut session = Connection::new(&vt, 20, 3);
    let hello = session.on_frame(hello_with(ServerCapabilities::new()));
    let Some(FrameKind::GetMetadata { request_id, .. }) = hello.send.last().map(|f| decode_one(f))
    else {
        panic!("HELLO_OK asks whoami last");
    };
    session.on_frame(FrameKind::MetadataValue {
        request_id,
        value: Some(record.to_vec()),
    });
    let reply = session.on_frame(state_reply(state_request(&hello.send[1]), sessions()));
    assert_eq!(
        attach_of(&reply.send[0]),
        (1, AttachTarget::ById(SessionId::new(1)))
    );
    attach_session(&mut session, 1, 1, 101, b"work$");
    session
}

#[wasm_bindgen_test]
async fn a_named_session_is_attached_instead_of_intake() {
    let (mut session, request_id) = asking_for("api").await;
    let reply = session.on_frame(state_reply(request_id, sessions()));
    assert_eq!(
        attach_of(&reply.send[0]),
        (1, AttachTarget::ById(SessionId::new(2)))
    );
}

#[wasm_bindgen_test]
async fn a_session_key_names_its_session_too() {
    let (mut session, request_id) = asking_for(&session_key(2).to_string()).await;
    let reply = session.on_frame(state_reply(request_id, sessions()));
    assert_eq!(
        attach_of(&reply.send[0]),
        (1, AttachTarget::ById(SessionId::new(2)))
    );
}

#[wasm_bindgen_test]
async fn a_missing_session_is_reported_and_nothing_is_created() {
    let (mut session, request_id) = asking_for("nope").await;
    let reply = session.on_frame(state_reply(request_id, sessions()));
    assert!(reply.send.is_empty(), "no ATTACH, so nothing is created");
    let message = reply.fatal.expect("the page says the session is missing");
    assert!(message.contains("\"nope\""), "{message}");
    assert!(phux_web::session::is_missing_session(&message), "{message}");
    assert!(session.is_refused(), "a redial would only be refused again");
}

/// The picker lists, `DETACH` drops the old session's late frames, and
/// `DETACHED` attaches the chosen one under a fresh attach id. A redial
/// afterwards asks for the session switched to, not the first one.
#[wasm_bindgen_test]
async fn a_switch_detaches_and_attaches_the_chosen_session_on_one_connection() {
    let mut session = attached_to_work(CONTROL).await;
    assert!(row0(&session).starts_with("work$"));
    assert!(session.can_switch_sessions());
    assert!(
        session.switch_session_frame(SessionId::new(2)).is_none(),
        "nothing to switch to before the list"
    );
    let list = session.session_list_request().expect("list request");
    let listed = session.on_frame(state_reply(state_request(&list), sessions()));
    assert!(listed.panes);
    assert_eq!(
        session.session_list().map(|list| list.map(<[_]>::len)),
        Some(Ok(2))
    );
    assert!(
        session.switch_session_frame(SessionId::new(1)).is_none(),
        "already open"
    );

    let detach = session
        .switch_session_frame(SessionId::new(2))
        .expect("DETACH");
    assert!(matches!(decode_one(&detach), FrameKind::Detach));
    let late = session.on_frame(Gen::on(ResourceId::local(101), 1).output(1, &b"late"[..]));
    assert!(late.fatal.is_none(), "{:?}", late.fatal);
    let detached = session.on_frame(FrameKind::Detached {
        reason: Some(DetachReason::Requested),
        message: String::new(),
    });
    assert_eq!(
        attach_of(&detached.send[0]),
        (2, AttachTarget::ById(SessionId::new(2)))
    );
    assert!(!session.is_attach_ready());

    attach_session(&mut session, 2, 2, 201, b"api$");
    assert!(session.is_attach_ready());
    assert_eq!(session.attached_session(), Some(SessionId::new(2)));
    assert!(row0(&session).starts_with("api$"));
    assert!(session.pane_terminal(&ResourceId::local(101)).is_none());
    assert_eq!(session.requested_session(), Some("api"));

    let (mut redial, request_id) = asking_for("api").await;
    let reply = redial.on_frame(state_reply(request_id, sessions()));
    assert_eq!(
        attach_of(&reply.send[0]),
        (1, AttachTarget::ById(SessionId::new(2)))
    );
}

#[wasm_bindgen_test]
async fn a_share_link_is_never_offered_another_session() {
    let mut session = attached_to_work(SHARE_LINK).await;
    assert!(session.view_only());
    assert!(!session.can_switch_sessions());
    assert!(session.session_list_request().is_none());
    assert!(session.switch_session_frame(SessionId::new(2)).is_none());
}
