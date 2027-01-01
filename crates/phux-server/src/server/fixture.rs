//! A host and a client that nothing is connected to.

use phux_core::PrincipalId;
use phux_core::actor::PrincipalKind;
use phux_protocol::v2 as wire;
use tokio_util::sync::CancellationToken;

use super::client::{Client, Out};
use super::host::{Host, owner};
use super::measured;
use super::rights::{Rights, tests::a_model};
use super::typed_on::Typing;
use crate::audit::AuditActor;
use crate::policy::ConnectionGrant;

pub(super) fn a_host() -> Result<(tempfile::TempDir, Host), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let host = measured::a_host(dir.path())?;
    Ok((dir, host))
}

pub(super) fn a_client(id: u32, out: Out) -> Client {
    Client {
        features: Vec::new(),
        id,
        name: "test".to_owned(),
        platform: None,
        rights: Rights::new(&ConnectionGrant::owner(), false, &a_model()),
        calls: 0,
        listens: 0,
        kind: PrincipalKind::Human,
        caller: owner(),
        has_left: false,
        actor: AuditActor::server(),
        proof: None,
        link: None,
        is_own: false,
        chunk: 1024,
        wants: wire::Subscription::default(),
        shown: super::shown::Drawn::default(),
        streams: 1,
        out,
        typing: Typing::begins(PrincipalId::Owner),
        gone: CancellationToken::new(),
    }
}
