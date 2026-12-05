//! A scene's first session with a stored arrangement, as an organized
//! server keeps one: its tabs and their split trees. With it the window
//! lays out, zooms, drags a divider and moves tab to tab through its own
//! code (`Desk::refresh_layout`), as it does against a server, rather than
//! falling back to the lone pane it shows when the replica has none.

use phux_client_core::layout::ArrangementDoc;
use phux_client_core::layout::wire::{EntryBinding, HandleMap, to_protocol};
use phux_client_runtime::Client;
use phux_client_runtime::control::ControlPlane;
use phux_protocol::ResourceKind;
use phux_protocol::ids::{
    ArrangementKey, AuthorityId, ResourceId, ResourceKey, Revision, SessionId, SessionKey,
};
use phux_protocol::wire::frame::{
    ArrangementOwner, ArrangementValue, CommandValue, OrganizationPage, ResourceRecord,
    SessionRecord,
};

use super::terminal::DURABLE_AUTHORITY;
use crate::wire_fixture::answer;

/// The first session's durable key, as the organized fixture server names it.
fn session() -> SessionKey {
    SessionKey::new([1; 16]).expect("nonzero key")
}

fn arrangement() -> ArrangementKey {
    ArrangementKey::new([0x31; 16]).expect("nonzero key")
}

/// Terminal `n`'s durable record in the first session.
fn record(n: u32) -> ResourceRecord {
    let byte = 0x40 + u8::try_from(n).expect("a few terminals");
    ResourceRecord::new(
        ResourceKey::new([byte; 16]).expect("nonzero key"),
        session(),
        Revision::new(1),
    )
    .with_live(Some(ResourceId::local(n)))
    .with_kind(ResourceKind::Terminal)
}

/// Give `client`'s organization (an organized replica's: `Replica::durable`)
/// the first session holding `terminals` and `doc` as its arrangement.
pub(crate) fn arrange(client: &Client, terminals: u32, doc: &ArrangementDoc) {
    let records: Vec<_> = (1..=terminals).map(record).collect();
    // Each new document a revision past the one held; the first comes
    // with the session's record naming it.
    let held = client.organization().arrangement_document(&session());
    let revision = held.map_or(1, |(_, held, ..)| held.get() + 1);
    if revision == 1 {
        let request = client
            .with_control(ControlPlane::refresh_organization)
            .expect("an organized server");
        let page = OrganizationPage::new(
            AuthorityId::new(DURABLE_AUTHORITY).expect("nonzero authority"),
            Revision::new(2),
            0,
        )
        .with_sessions(vec![
            SessionRecord::new(session(), "budget", Revision::new(2))
                .with_members(terminals)
                .with_arrangement(Some(arrangement()))
                .with_live(Some(SessionId::new(1))),
        ])
        .with_resources(records.clone());
        answer(
            client,
            request,
            CommandValue::OrganizationPage(Box::new(page)),
        );
    }
    let request = client
        .with_control(|control| control.fetch_arrangement(arrangement()))
        .expect("an organized server");
    let handles = HandleMap::from_pairs(records.iter().map(|r| (r.key, r.live.clone())));
    let value = ArrangementValue::new(
        arrangement(),
        ArrangementOwner::Session(session()),
        Revision::new(revision),
        to_protocol(doc, &handles, &EntryBinding::default()).expect("a document"),
    );
    answer(client, request, CommandValue::Arrangement(Box::new(value)));
    let _ = client.take_outbound();
}
