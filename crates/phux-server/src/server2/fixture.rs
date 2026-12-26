//! A host and a client that nothing is connected to.

use phux_core::actor::PrincipalKind;
use phux_core::{FreshKeys as _, InstanceId};
use phux_protocol::v2 as wire;
use tokio_util::sync::CancellationToken;

use super::client::{Client, Out};
use super::handover::Door;
use super::host::{Host, owner};
use super::keep::Stored;
use super::rest::Rest;
use super::rights::{Rights, tests::a_model};
use super::settings::{Current, Settings};
use crate::audit::AuditActor;
use crate::creators::Registry;
use crate::policy::ConnectionGrant;
use crate::state::{OsKeys, now_stamp};

pub(super) fn a_host() -> Result<(tempfile::TempDir, Host), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let opened = super::open(&dir.path().join("store"), now_stamp())?;
    let stored = Stored::new(opened.store, opened.journal_seq);
    let server = InstanceId::from_bytes(OsKeys.fresh());
    let rest = Rest::new(InstanceId::from_bytes([7; 16]));
    let registry = Registry::new(opened.model, stored, rest, server, Box::new(OsKeys));
    let registry = registry.map_err(|why| why.to_string())?;
    let host = Host::new(
        registry,
        server,
        "test".to_owned(),
        Current::new(Settings::fixed(&phux_config::Config::default())),
        Vec::new(),
        super::JUDGES_WITHIN,
        Door::new(None).0,
    );
    Ok((dir, host))
}

pub(super) fn a_client(id: u32, out: Out) -> Client {
    Client {
        id,
        name: "test".to_owned(),
        platform: None,
        rights: Rights::new(&ConnectionGrant::owner(), false, &a_model()),
        calls: 0,
        kind: PrincipalKind::Human,
        caller: owner(),
        actor: AuditActor::server(),
        proof: None,
        chunk: 1024,
        wants: wire::Subscription::default(),
        streams: 1,
        out,
        gone: CancellationToken::new(),
    }
}
