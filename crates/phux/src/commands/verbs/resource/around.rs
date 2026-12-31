//! Who types into a block, whose window sizes it, and what listens in it.

use std::fmt;

use phux_client::blocks::{LinkError, same};
use phux_client::ports::{ListeningPort, PortsRecord};
use phux_client_core::blocks::{ClientRef, LastTyped};
use phux_core::block::BlockKey;
use phux_protocol::v2 as wire;
use phux_protocol::v2::terminal::{PORTS, PORTS_JSON};
use serde::Serialize;

use super::super::{Refusal, Server};

/// A client, in the words that 1.x has for one.
#[derive(Debug, Serialize)]
pub(super) struct Client {
    client: u32,
    client_name: String,
}

impl Client {
    fn of(client: &ClientRef) -> Self {
        Self {
            client: client.id,
            client_name: client.name.clone(),
        }
    }
}

/// The client that typed last. It may have left since.
#[derive(Debug, Serialize)]
pub(super) struct Typist {
    #[serde(flatten)]
    client: Client,
    /// `None`: it does not say.
    platform: Option<String>,
    /// It came over a network or ssh.
    remote: bool,
}

impl Typist {
    fn of(typed: &LastTyped) -> Self {
        Self {
            client: Client::of(&typed.client),
            platform: typed.platform.clone(),
            remote: typed.remote,
        }
    }
}

impl fmt::Display for Typist {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let platform = self.platform.as_deref().unwrap_or("unknown platform");
        let from = if self.remote { "remote" } else { "local" };
        write!(f, "{} ({platform}, {from})", self.client.client_name)
    }
}

#[derive(Debug, Default, Serialize)]
pub(super) struct Around {
    /// Who has the keyboard to itself. Nobody: all who may can type.
    controller: Option<Client>,
    sized_by: Option<Client>,
    /// `None`: nobody since the server started, or it is not to be known.
    pub(super) last_typed_by: Option<Typist>,
    /// `None`: its creator does not say, or could not see.
    pub(super) ports: Option<Vec<ListeningPort>>,
    /// More listen than are named here.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    more_ports: bool,
}

pub(super) async fn read(server: &mut Server, of: &wire::Match) -> Result<Around, Refusal> {
    let key: BlockKey = same(&of.block.block).map_err(LinkError::from)?;
    let live = server.view()?.live_of(key);
    let lease = live.and_then(|live| live.lease.as_ref());
    let size = live.and_then(|live| live.size.as_ref()?.owner.as_ref());
    let controller = lease.map(|lease| Client::of(&lease.holder));
    let sized_by = size.map(Client::of);
    let last_typed_by = live.and_then(|live| live.typed.as_ref()).map(Typist::of);
    let listening = ports(server, of).await?;
    let more_ports = listening.as_ref().is_some_and(|record| record.more);
    Ok(Around {
        controller,
        sized_by,
        last_typed_by,
        ports: listening.map(|record| record.ports),
        more_ports,
    })
}

/// Any creator can declare the method.
pub(in super::super) async fn ports(
    server: &mut Server,
    of: &wire::Match,
) -> Result<Option<PortsRecord>, Refusal> {
    let flavor = server.declared(of).await?;
    if !flavor.is_some_and(|flavor| flavor.methods.iter().any(|one| one.name == PORTS)) {
        return Ok(None);
    }
    let nothing = wire::Opaque {
        format: PORTS_JSON.into(),
        bytes: Vec::new().into(),
    };
    match server.link.read_block(of.block, PORTS, nothing).await {
        Ok(said) => Ok(serde_json::from_slice(&said.bytes).ok()),
        Err(LinkError::Refused(_)) => Ok(None),
        Err(why) => Err(why.into()),
    }
}
