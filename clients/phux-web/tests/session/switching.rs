//! `?session=`, switching sessions on one connection, and share links.

use phux_protocol::wire::frame::DetachReason;
use phux_web::session::{SessionPin, SwitchNews, is_missing_session};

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

/// The server's refusal of an `ATTACH`: an `ERROR` with no request id.
fn not_found(message: &str) -> FrameKind {
    FrameKind::Error {
        request_id: None,
        code: ErrorCode::SessionNotFound,
        message: message.to_owned(),
    }
}

/// A connection to an organization server pinned to `pin`, and the
/// `GET_STATE` it sent in place of the Intake read.
async fn pinned(pin: SessionPin) -> (Connection, u32) {
    let vt = Vt::load().await.expect("load engine");
    let mut session = Connection::new(&vt, 20, 3);
    session.pin_session(Some(pin));
    let hello = session.on_frame(hello_with(organization_caps()));
    (session, state_request(&hello.send[1]))
}

async fn asking_for(wanted: &str) -> (Connection, u32) {
    pinned(SessionPin::Url(wanted.to_owned())).await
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
    let attached = session.on_frame(attached_frame(attach_id, snapshot, 1));
    assert!(attached.fatal.is_none(), "{:?}", attached.fatal);
    Gen::on(terminal, u64::from(attach_id)).publish(session, RAW, (20, 3), text);
    let ready = session.on_frame(FrameKind::AttachReady { attach_id });
    assert!(ready.fatal.is_none(), "{:?}", ready.fatal);
}

/// A connection whose whoami answered `record`, attached to `work`
/// (terminal @101) as the most recent session.
async fn attached_to_work(record: Option<&[u8]>) -> Connection {
    let vt = Vt::load().await.expect("load engine");
    let mut session = Connection::new(&vt, 20, 3);
    let hello = session.on_frame(hello_with(ServerCapabilities::new()));
    let Some(FrameKind::GetMetadata { request_id, .. }) = hello.send.last().map(|f| decode_one(f))
    else {
        panic!("HELLO_OK asks whoami last");
    };
    session.on_frame(FrameKind::MetadataValue {
        request_id,
        value: record.map(<[u8]>::to_vec),
    });
    let reply = session.on_frame(state_reply(state_request(&hello.send[1]), sessions()));
    assert_eq!(
        attach_of(&reply.send[0]),
        (1, AttachTarget::ById(SessionId::new(1)))
    );
    attach_session(&mut session, 1, 1, 101, b"work$");
    session
}

/// From `work`, list the sessions, pick `api`, and answer the `DETACH`:
/// the `ATTACH` for `api` that follows.
fn detached_toward_api(session: &mut Connection) -> Vec<u8> {
    let list = session.session_list_request().expect("list request");
    let listed = session.on_frame(state_reply(state_request(&list), sessions()));
    assert!(listed.panes);
    let detach = session
        .switch_session_frame(SessionId::new(2))
        .expect("DETACH");
    assert!(matches!(decode_one(&detach), FrameKind::Detach));
    let late = session.on_frame(Gen::on(ResourceId::local(101), 1).output(1, &b"late"[..]));
    assert!(late.fatal.is_none(), "{:?}", late.fatal);
    let mut detached = session.on_frame(FrameKind::Detached {
        reason: Some(DetachReason::Requested),
        message: String::new(),
    });
    detached.send.remove(0)
}

#[wasm_bindgen_test]
async fn a_named_session_is_attached_instead_of_intake() {
    for wanted in ["api".to_owned(), session_key(2).to_string()] {
        let (mut session, request_id) = asking_for(&wanted).await;
        let reply = session.on_frame(state_reply(request_id, sessions()));
        assert_eq!(
            attach_of(&reply.send[0]),
            (1, AttachTarget::ById(SessionId::new(2))),
            "{wanted}"
        );
    }
}

#[wasm_bindgen_test]
async fn a_missing_session_is_reported_and_nothing_is_created() {
    let (mut session, request_id) = asking_for("nope").await;
    let reply = session.on_frame(state_reply(request_id, sessions()));
    assert!(reply.send.is_empty(), "no ATTACH, so nothing is created");
    let message = reply.fatal.expect("the page says the session is missing");
    assert!(message.contains("\"nope\""), "{message}");
    assert!(is_missing_session(&message), "{message}");
    assert!(session.is_refused(), "a redial would only be refused again");
}

/// Without a readable state a `?session=` name is asked for by name, and
/// the server's refusal of that `ATTACH` is the missing-session notice; a
/// key cannot be asked for, so it fails at once; and a refused `Last`
/// says there is nothing to attach. None leaves the page waiting.
#[wasm_bindgen_test]
async fn a_refused_first_attach_says_so_instead_of_waiting() {
    let unreadable = |request_id| command_err(request_id, ErrorCode::InvalidCommand, "no");

    let (mut session, request_id) = asking_for("nope").await;
    let reply = session.on_frame(unreadable(request_id));
    assert_eq!(
        attach_of(&reply.send[0]).1,
        AttachTarget::ByName("nope".to_owned())
    );
    let refused = session.on_frame(not_found("session \"nope\" not found"));
    let message = refused.fatal.expect("visible failure");
    assert!(
        is_missing_session(&message) && message.contains("nope"),
        "{message}"
    );

    let key = session_key(9).to_string();
    let (mut session, request_id) = asking_for(&key).await;
    let reply = session.on_frame(unreadable(request_id));
    assert!(reply.send.is_empty(), "no ATTACH names a key");
    assert!(is_missing_session(&reply.fatal.expect("visible failure")));

    let vt = Vt::load().await.expect("load engine");
    let mut session = Connection::new(&vt, 20, 3);
    let hello = session.on_frame(hello_with(ServerCapabilities::new()));
    let reply = session.on_frame(unreadable(state_request(&hello.send[1])));
    assert_eq!(attach_of(&reply.send[0]).1, AttachTarget::Last);
    let refused = session.on_frame(not_found("no session"));
    assert!(
        refused
            .fatal
            .expect("visible failure")
            .contains("no session to attach")
    );
    assert!(session.is_refused());
}

/// The picker lists, `DETACH` drops the old session's late frames, and
/// `DETACHED` attaches the chosen one under a fresh attach id. Only its
/// `ATTACHED` tells the page, and a redial then asks for it by key.
#[wasm_bindgen_test]
async fn a_switch_detaches_and_attaches_the_chosen_session_on_one_connection() {
    let mut session = attached_to_work(Some(CONTROL)).await;
    assert!(row0(&session).starts_with("work$"));
    assert!(session.can_switch_sessions());
    assert!(
        session.switch_session_frame(SessionId::new(2)).is_none(),
        "nothing to switch to before the list"
    );
    let attach = detached_toward_api(&mut session);
    assert_eq!(
        attach_of(&attach),
        (2, AttachTarget::ById(SessionId::new(2)))
    );
    assert!(!session.is_attach_ready());
    assert_eq!(session.take_switch_news(), None, "not until ATTACHED");

    attach_session(&mut session, 2, 2, 201, b"api$");
    assert!(session.is_attach_ready());
    assert_eq!(session.attached_session(), Some(SessionId::new(2)));
    assert!(row0(&session).starts_with("api$"));
    assert!(session.pane_terminal(&ResourceId::local(101)).is_none());
    assert_eq!(
        session.take_switch_news(),
        Some(SwitchNews::Switched("api".to_owned()))
    );
    let pin = session.session_pin().cloned().expect("pinned");
    assert_eq!(pin, SessionPin::Switched(session_key(2).to_string()));

    // The redial finds it by key even if it was renamed since.
    let (mut redial, request_id) = pinned(pin).await;
    let renamed =
        vec![SessionInfo::new(SessionId::new(2), "api-v2").with_key(Some(session_key(2)))];
    let reply = redial.on_frame(state_reply(request_id, renamed));
    assert_eq!(
        attach_of(&reply.send[0]),
        (1, AttachTarget::ById(SessionId::new(2)))
    );
}

/// The chosen session vanished between the list and the `ATTACH`: the
/// server refuses it, and the page goes back to the one it left.
#[wasm_bindgen_test]
async fn a_refused_switch_goes_back_to_the_session_it_left() {
    let mut session = attached_to_work(Some(CONTROL)).await;
    let attach = detached_toward_api(&mut session);
    assert_eq!(attach_of(&attach).0, 2);
    let back = session.on_frame(not_found("session id 2 not found"));
    assert!(back.fatal.is_none(), "{:?}", back.fatal);
    assert_eq!(
        attach_of(&back.send[0]),
        (3, AttachTarget::ById(SessionId::new(1)))
    );
    attach_session(&mut session, 3, 1, 101, b"work$");
    assert!(row0(&session).starts_with("work$"));
    assert_eq!(
        session.take_switch_news(),
        Some(SwitchNews::Returned(
            "\"api\" is gone; back on \"work\"".to_owned()
        ))
    );
    assert_eq!(session.session_pin(), None, "the pin is what it was");
    assert!(session.switch_session_frame(SessionId::new(2)).is_some());
}

#[wasm_bindgen_test]
async fn a_switch_with_nowhere_to_go_back_to_fails_visibly() {
    let mut session = attached_to_work(Some(CONTROL)).await;
    detached_toward_api(&mut session);
    session.on_frame(not_found("session id 2 not found"));
    let gone = session.on_frame(not_found("session id 1 not found"));
    let message = gone.fatal.expect("visible failure");
    assert!(
        message.contains("\"api\" is gone, and so is \"work\""),
        "{message}"
    );
    assert!(!session.is_refused(), "a redial chooses afresh");
}

/// A switched-to session gone by the redial is not a hard stop: the page
/// falls back to Intake, unlike a `?session=` the URL named.
#[wasm_bindgen_test]
async fn a_switched_session_gone_on_redial_falls_back_to_intake() {
    let (mut session, request_id) = pinned(SessionPin::Switched(session_key(7).to_string())).await;
    let reply = session.on_frame(state_reply(request_id, sessions()));
    assert!(reply.fatal.is_none());
    assert!(matches!(
        decode_one(&reply.send[0]),
        FrameKind::Command {
            command: Command::GetOrganization {
                filter: OrgFilter::Intake,
                ..
            },
            ..
        }
    ));
    assert_eq!(session.session_pin(), None);
}

#[wasm_bindgen_test]
async fn a_share_link_or_an_unknown_principal_is_offered_no_other_session() {
    for record in [Some(SHARE_LINK), None] {
        let mut session = attached_to_work(record).await;
        assert!(!session.can_switch_sessions());
        assert!(session.session_list_request().is_none());
        assert!(session.switch_session_frame(SessionId::new(2)).is_none());
    }
}
