//! Embedded protocol fixture with real organization, arrangement, terminal
//! replicas and a document sibling. No server and no manufactured view IDs.

use phux_client_core::layout::wire::{EntryBinding, HandleMap, to_protocol};
use phux_client_core::layout::{ArrangementDoc, Group, LayoutState};
use phux_client_runtime::{
    Client, Runtime as ClientRuntime,
    control::{ControlOptions, ControlPlane},
};
use phux_protocol::{
    ResourceKind,
    ids::{
        ArrangementKey, AuthorityId, BootstrapId, ResourceKey, Revision, SessionId, SessionKey,
        StreamId, WindowId,
    },
    wire::{
        frame::{
            ArrangementOwner, ArrangementValue, AttachTarget, CommandValue, FrameKind,
            OrganizationPage, ResourceRecord, SessionRecord,
        },
        info::{ResourceInfo, SessionInfo, SessionSnapshot},
    },
};
use rune::Runtime;
use std::fmt::Write as _;
use std::sync::Arc;

use super::*;
use crate::wire_fixture::{answer, attach_id, bootstrap, hello, organization_request};

fn session() -> SessionKey {
    SessionKey::new([1; 16]).unwrap()
}
fn arrangement() -> ArrangementKey {
    ArrangementKey::new([3; 16]).unwrap()
}

pub(super) use crate::wire_fixture::outbound;

pub(super) fn doc() -> ArrangementDoc {
    let mut doc = ArrangementDoc {
        groups: vec![Group::new(
            "spatial".into(),
            LayoutState {
                tree: Some(tree()),
                ..LayoutState::default()
            },
        )],
        active: 0,
        slots: Vec::new(),
    };
    doc.add_group("other".into(), id(5));
    doc.active = 0;
    doc
}

pub(super) fn stored(client: &Client) -> ArrangementDoc {
    client
        .organization()
        .arrangement_document(&session())
        .unwrap()
        .2
}

fn records() -> Vec<ResourceRecord> {
    (1..=6)
        .map(|n| {
            ResourceRecord::new(
                ResourceKey::new([n; 16]).unwrap(),
                session(),
                Revision::new(1),
            )
            .with_live(Some(id(u32::from(n))))
            .with_kind(if n == 4 || n == 6 {
                ResourceKind::AccessibilityTree
            } else {
                ResourceKind::Terminal
            })
            .with_name(Some(match n {
                1 => "Build".into(),
                2 => "Tests".into(),
                3 => "Logs".into(),
                _ => format!("Pane {n}"),
            }))
        })
        .collect()
}

pub(super) fn install(client: &Client, doc: &ArrangementDoc, revision: u64) {
    let request = client
        .with_control(|control| control.fetch_arrangement(arrangement()))
        .unwrap();
    let records = records();
    let map = HandleMap::from_pairs(records.iter().map(|r| (r.key, r.live.clone())));
    let value = ArrangementValue::new(
        arrangement(),
        ArrangementOwner::Session(session()),
        Revision::new(revision),
        to_protocol(doc, &map, &EntryBinding::default()).unwrap(),
    );
    answer(client, request, CommandValue::Arrangement(Box::new(value)));
}

/// The server's answer to the organization request `request`.
pub(super) fn organize(client: &Client, request: u32) {
    let page = OrganizationPage::new(AuthorityId::new([1; 16]).unwrap(), Revision::new(1), 0)
        .with_sessions(vec![
            SessionRecord::new(session(), "work", Revision::new(1))
                .with_members(6)
                .with_arrangement(Some(arrangement()))
                .with_live(Some(SessionId::new(1))),
        ])
        .with_resources(records());
    answer(
        client,
        request,
        CommandValue::OrganizationPage(Box::new(page)),
    );
}

/// What a fixture's server is like.
#[derive(Clone, Copy)]
struct Server {
    /// It answers the fetch of the session's arrangement during boot.
    arranged: bool,
    /// It serves pane metadata (L3): the sizer records reach the window.
    metadata: bool,
    /// It answers the organization request before the attach. One that
    /// does not is answered by [`organize`].
    organized: bool,
}

/// A fixture's window, in points: a phone's, and a desktop's wide enough
/// to dock its sidebar.
const NARROW: (f32, f32) = (393.0, 852.0);
const WIDE: (f32, f32) = (1100.0, 720.0);

/// Boot `client` against `server`; the organization request's id.
fn boot(client: &Client, server: Server) -> u32 {
    client.with_control(ControlPlane::connection_opened);
    outbound(client);
    let greeting = if server.metadata {
        hello_with_metadata()
    } else {
        hello(1, true)
    };
    client.feed(greeting).unwrap();
    let sent = outbound(client);
    let request = organization_request(&sent).unwrap();
    let attach_id = attach_id(&sent).unwrap();
    if server.organized {
        organize(client, request);
    }
    if server.arranged {
        install(client, &doc(), 1);
    }
    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), id(1))
        .with_sessions(vec![
            SessionInfo::new(SessionId::new(1), "work").with_key(Some(session())),
        ])
        .with_resources(
            records()
                .iter()
                .map(|r| {
                    ResourceInfo::new(r.live.clone().unwrap(), WindowId::new(1), 80, 24)
                        .with_kind(r.kind)
                        .with_session(Some(SessionId::new(1)))
                        .with_title(Some(
                            match r.live.as_ref().unwrap().local_id().unwrap() {
                                1 => "Build",
                                2 => "Tests",
                                3 => "Logs",
                                _ => "Shell",
                            }
                            .to_owned(),
                        ))
                })
                .collect(),
        );
    crate::wire_fixture::attached(client, attach_id, snapshot);
    for record in records()
        .iter()
        .filter(|r| r.kind == ResourceKind::Terminal)
    {
        let n = record.live.as_ref().unwrap().local_id().unwrap();
        let payload = (0..100).fold(String::new(), |mut out, line| {
            let _ = write!(out, "Pane {n} history line {line}\r\n");
            out
        });
        bootstrap(
            client,
            &id(n),
            [u64::from(n), 1],
            [80, 24],
            payload.as_bytes(),
        );
    }
    client.feed(FrameKind::AttachReady { attach_id }).unwrap();
    request
}

pub(super) fn fixture(phone: bool) -> (Arc<Client>, Runtime<Desk>) {
    let server = Server {
        arranged: true,
        metadata: false,
        organized: true,
    };
    fixture_with(phone, server, NARROW).0
}

/// A desktop window whose session has an arrangement the replica does not
/// hold yet; [`install`] delivers it.
pub(super) fn fixture_awaiting_arrangement() -> (Arc<Client>, Runtime<Desk>) {
    let server = Server {
        arranged: false,
        metadata: false,
        organized: true,
    };
    fixture_with(false, server, NARROW).0
}

/// A desktop window on a connection whose server has not answered the
/// organization request yet, and the request for [`organize`]: all the
/// window knows of its session is the attach's own list.
pub(super) fn fixture_awaiting_organization() -> (Arc<Client>, Runtime<Desk>, u32) {
    let server = Server {
        arranged: false,
        metadata: false,
        organized: false,
    };
    let ((client, rt), request) = fixture_with(false, server, NARROW);
    (client, rt, request)
}

/// [`fixture_with_sizers`], in a window wide enough to dock its sidebar.
pub(super) fn fixture_wide() -> (Arc<Client>, Runtime<Desk>) {
    let server = Server {
        arranged: true,
        metadata: true,
        organized: true,
    };
    fixture_with(false, server, WIDE).0
}

/// A desktop window on a server that says who sized each pane.
pub(super) fn fixture_with_sizers() -> (Arc<Client>, Runtime<Desk>) {
    let server = Server {
        arranged: true,
        metadata: true,
        organized: true,
    };
    fixture_with(false, server, NARROW).0
}

/// Server 1's organized hello, serving metadata too.
fn hello_with_metadata() -> FrameKind {
    use phux_protocol::caps::{
        Layer, LayerSet, ServerCapabilities, ServerFeatureExt, ServerFeatureExtSet,
    };
    let layers = LayerSet::with(&[Layer::L1, Layer::L2, Layer::L3]);
    phux_wire_fixtures::HelloOk::new(vec![1; 16], ServerCapabilities::new().with_layers(layers))
        .features_ext(ServerFeatureExtSet::with(&[
            ServerFeatureExt::Organization,
            ServerFeatureExt::SlotTabs,
        ]))
        .build()
}

fn fixture_with(
    phone: bool,
    server: Server,
    window: (f32, f32),
) -> ((Arc<Client>, Runtime<Desk>), u32) {
    let client = Arc::new(ClientRuntime::embedded(ControlOptions {
        attach: Some(AttachTarget::ByName("work".into())),
        ..ControlOptions::default()
    }));
    let request = boot(&client, server);
    let mut desk = crate::test_support::window().with_phone(phone);
    assert_eq!(
        desk.settings.font_size,
        crate::grid::DEFAULT_FONT_SIZE,
        "isolated before the first frame"
    );
    assert!(!desk.prefs.is_persistent());
    desk.link.heard = true;
    desk.connection.client = Some(Arc::clone(&client));
    // Keyboard down: navigation is what these tests drive, and typing
    // tucks the tabs and the Move/Panes toolbar away.
    if let Some(phone) = desk.phone.as_mut() {
        phone.keyboard = false;
    }
    let mut rt = crate::test_support::app(desk, window, 2.0);
    rt.on_key = Some(Desk::key);
    poll(&mut rt);
    settle_springs(&mut rt);
    outbound(&client);
    ((client, rt), request)
}

/// One poll at the fixture's clock, then a frame.
pub(super) fn poll(rt: &mut Runtime<Desk>) {
    poll_at(rt, 1.0);
}

pub(super) use crate::test_support::drive::{poll_at, settle_springs};

pub(super) fn focus(rt: &Runtime<Desk>) -> ResourceId {
    rt.state.connection.shown.as_ref().unwrap().resource.clone()
}

pub(super) use crate::ui::element as geometry;

/// Lower the keyboard so the tab strip shows: typing tucks it away.
pub(super) fn show_tabs(rt: &mut Runtime<Desk>) {
    rt.update(|d, _| d.phone.as_mut().unwrap().keyboard = false);
    settle_springs(rt);
}

pub(super) use crate::test_support::drive::tap;

pub(super) fn open_picker(rt: &mut Runtime<Desk>) {
    tap(rt, "phone-more", 1.0);
    settle_springs(rt);
    tap(rt, "phone-pane-picker", 1.0);
    settle_springs(rt);
}

pub(super) fn swipe_origin(rt: &Runtime<Desk>, vertical: bool) -> (f32, f32) {
    let [x, y, w, h] = geometry(rt, "phone-spatial-stage").rect;
    (x + if vertical { w - 16.0 } else { w / 2.0 }, y + h / 2.0)
}

pub(super) fn touch(rt: &mut Runtime<Desk>, phase: rune::TouchPhase, x: f32, y: f32) {
    rt.touch(1, phase, x, y, 1.0);
    rt.frame(1.0 / 60.0);
}

pub(super) fn no_input(client: &Client) {
    for frame in outbound(client) {
        assert!(
            !matches!(
                frame,
                FrameKind::InputKey { .. }
                    | FrameKind::InputPaste { .. }
                    | FrameKind::InputMouse { .. }
            ),
            "navigation sent {frame:?}"
        );
    }
}

pub(super) fn output(client: &Client, n: u32, seq: u64, bytes: &[u8]) {
    client
        .feed(FrameKind::ResourceOutput {
            terminal_id: id(n),
            stream_id: StreamId::new(u64::from(n)).unwrap(),
            bootstrap_id: BootstrapId::new(1).unwrap(),
            seq,
            bytes: bytes.to_vec().into(),
        })
        .unwrap();
}

pub(super) fn remove_document(client: &Client, n: u8) {
    client
        .feed(FrameKind::Event {
            terminal: None,
            stamp: Some(Box::new(phux_protocol::wire::frame::EventStamp::new(1, 0))),
            event: phux_protocol::wire::frame::AgentEvent::ResourceRemoved {
                resource: ResourceKey::new([n; 16]).unwrap(),
                session: session(),
                kind: ResourceKind::AccessibilityTree,
            },
        })
        .unwrap();
}
