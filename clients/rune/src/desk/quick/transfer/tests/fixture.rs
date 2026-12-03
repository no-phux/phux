use super::*;
use phux_client_runtime::control::ControlOptions;
use phux_protocol::{
    ids::{ArrangementKey, AuthorityId, ResourceKey, ResourceKind, Revision, WindowId},
    wire::{
        frame::{
            Command, CommandValue, FrameKind, OrganizationPage, ResourceRecord, SessionRecord,
        },
        info::{ResourceInfo, SessionInfo, SessionSnapshot},
    },
};

pub(super) use crate::wire_fixture::outbound;

pub(super) fn session(n: u8) -> SessionKey {
    SessionKey::new([n; 16]).unwrap()
}

/// Embedded protocol driver only: no sockets, desktop, shortcuts or processes.
pub(super) fn connected() -> (Arc<Client>, Desk) {
    use phux_protocol::caps::ServerFeatureExt::{Organization, SlotTabs};
    let options = ControlOptions {
        attach: Some(AttachTarget::ByName("work".to_owned())),
        ..ControlOptions::default()
    };
    let (client, sent) = crate::wire_fixture::greeted(
        options,
        crate::wire_fixture::caps(&[Organization, SlotTabs]),
    );
    let attach_id = crate::wire_fixture::attach_id(&sent).unwrap();
    let page = OrganizationPage::new(AuthorityId::new([1; 16]).unwrap(), Revision::new(1), 0)
        .with_sessions(vec![
            SessionRecord::new(session(1), "work", Revision::new(1))
                .with_live(Some(SessionId::new(1)))
                .with_arrangement(Some(arrangement(1))),
            SessionRecord::new(session(2), "quick", Revision::new(1))
                .with_live(Some(SessionId::new(2)))
                .with_arrangement(Some(arrangement(2)))
                .with_members(1),
        ])
        .with_resources(vec![
            ResourceRecord::new(
                ResourceKey::new([7; 16]).unwrap(),
                session(2),
                Revision::new(1),
            )
            .with_kind(ResourceKind::Terminal)
            .with_live(Some(terminal())),
            // A terminal a split of `terminal()` can place beside it.
            ResourceRecord::new(
                ResourceKey::new([8; 16]).unwrap(),
                session(1),
                Revision::new(1),
            )
            .with_kind(ResourceKind::Terminal)
            .with_live(Some(ResourceId::local(8))),
        ]);
    crate::wire_fixture::organization(&client, &sent, page);
    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), terminal())
        .with_sessions(vec![
            SessionInfo::new(SessionId::new(1), "work").with_key(Some(session(1))),
            SessionInfo::new(SessionId::new(2), "quick").with_key(Some(session(2))),
        ])
        .with_resources(vec![
            ResourceInfo::new(terminal(), WindowId::new(1), 80, 24)
                .with_session(Some(SessionId::new(2))),
        ]);
    crate::wire_fixture::attached(&client, attach_id, snapshot);
    client.feed(FrameKind::AttachReady { attach_id }).unwrap();
    let mut desk = crate::test_support::settings_window();
    desk.connection.status = Status::Attached;
    desk.connection.topology = client.topology();
    desk.connection.client = Some(client.clone());
    desk.connection.seed_view_sources(&[1; 16], &[]);
    let _ = client.take_activity();
    outbound(&client);
    (client, desk)
}

pub(super) fn begin(
    desk: &mut Desk,
    client: &Client,
) -> (u32, OperationId, Receiver<Result<(), String>>) {
    let (finish, result) = mpsc::channel();
    desk.adopt_quick(
        terminal(),
        Some(vec![1; 16]),
        Box::new(move |outcome| finish.send(outcome).unwrap()),
    );
    let operation = desk
        .connection
        .quick_move
        .as_ref()
        .expect("move queued")
        .operation;
    let request = outbound(client)
        .iter()
        .find_map(|frame| match frame {
            FrameKind::Command {
                request_id,
                command: Command::ResourceMove { .. },
            } => Some(*request_id),
            _ => None,
        })
        .expect("move submitted over the protocol");
    (request, operation, result)
}

pub(super) fn reply(desk: &mut Desk, client: &Client, request_id: u32, result: CommandResult) {
    client
        .feed(FrameKind::CommandResult { request_id, result })
        .unwrap();
    for event in client.take_activity().events {
        if let Event::OrganizationOperation { operation, outcome } = event {
            assert!(desk.apply(
                client,
                Event::OrganizationOperation { operation, outcome },
                &mut rune::Tx::default()
            ));
        }
    }
}

pub(super) fn terminal() -> ResourceId {
    ResourceId::local(7)
}

pub(super) fn arrangement(n: u8) -> ArrangementKey {
    ArrangementKey::new([n; 16]).unwrap()
}

pub(super) fn install_arrangement(client: &Client, n: u8) {
    use phux_client_core::layout::{
        ArrangementDoc,
        wire::{EntryBinding, HandleMap, to_protocol},
    };
    use phux_protocol::wire::frame::{ArrangementOwner, ArrangementValue};
    let request_id = client
        .with_control(|control| control.fetch_arrangement(arrangement(n)))
        .unwrap();
    let document = to_protocol(
        &ArrangementDoc::default(),
        &HandleMap::new(),
        &EntryBinding::default(),
    )
    .unwrap();
    let value = ArrangementValue::new(
        arrangement(n),
        ArrangementOwner::Session(session(n)),
        Revision::new(1),
        document,
    );
    crate::wire_fixture::answer(
        client,
        request_id,
        CommandValue::Arrangement(Box::new(value)),
    );
}
