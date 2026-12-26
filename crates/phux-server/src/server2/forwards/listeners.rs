//! Who listens for whom: on this computer for a client elsewhere, or there for
//! a port here. Every client can see all of them.

use std::cell::Cell;
use std::net::SocketAddr;
use std::rc::Rc;
use std::time::Duration;

use phux_config::machine_policy::MachinePolicy;
use phux_protocol::forward::{
    ForwardDirection, ForwardListener, ForwardSpec, ForwardTraffic, MAX_FORWARD_CLIENT_NAME_BYTES,
    MAX_FORWARD_LISTENERS, MAX_FORWARD_LISTENERS_PER_CONNECTION,
};
use phux_protocol::v2::forward as wire;
use phux_resource::creator::CallFailed;
use serde_json::json;
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;

use super::super::host::{Host, Server};
use super::super::machine::refused;
use super::{Open, record, said};
use crate::audit::{Kind, Outcome};
use crate::runtime::forward::{listen as sockets, literal, registry::shorten};

/// How long to wait after no connection could be taken: there may be no room
/// for another file.
const AGAIN: Duration = Duration::from_millis(100);

/// One that listens.
#[derive(Debug)]
pub(super) struct Listener {
    client: u32,
    direction: ForwardDirection,
    spec: ForwardSpec,
    since_ms: u64,
    /// What it carried, when it is this server that listens.
    traffic: Option<Traffic>,
    stop: CancellationToken,
}

/// What the connections of a listener carried. A clone is of the same one.
#[derive(Debug, Clone, Default)]
pub(super) struct Traffic {
    /// One more than are open, for the listener itself.
    open: Rc<()>,
    came: Rc<Cell<u64>>,
    went: Rc<Cell<u64>>,
}

impl Traffic {
    pub(super) fn came(&self, bytes: usize) {
        self.came.set(self.came.get() + bytes as u64);
    }

    pub(super) fn went(&self, bytes: usize) {
        self.went.set(self.went.get() + bytes as u64);
    }
}

impl Listener {
    fn at(&self) -> String {
        let at = literal(&self.spec.listen_host, self.spec.listen_port);
        at.escape_debug().to_string()
    }
}

/// Listen here for `client`.
pub(super) async fn listen(
    host: &Host,
    client: u32,
    mut spec: ForwardSpec,
) -> Result<ForwardListener, CallFailed> {
    let families = sockets::validate(&spec).map_err(said)?;
    host.with(|server, _| server.has_room_to_listen(client))?;
    let bound = sockets::bind(families, spec.listen_port).await;
    let bound = bound.map_err(|why| {
        let at = literal(&spec.listen_host, spec.listen_port);
        refused(format!("cannot listen on {at}: {why}"))
    })?;
    bound.listen_host.clone_into(&mut spec.listen_host);
    spec.listen_port = bound.port;
    let traffic = Traffic::default();
    let stop = CancellationToken::new();
    let listener = Listener {
        client,
        direction: ForwardDirection::Remote,
        spec,
        since_ms: phux_resource::now_unix_ms(),
        traffic: Some(traffic),
        stop: stop.clone(),
    };
    let listener = host.with(|server, _| server.keep_listener(listener, wire::LISTEN))?;
    for socket in bound.sockets {
        let takes = take_all(host.clone(), listener.id, socket);
        let stop = stop.clone();
        tokio::task::spawn_local(async move { stop.run_until_cancelled(takes).await });
    }
    Ok(listener)
}

/// Take every connection to `socket`.
async fn take_all(host: Host, listener: u64, socket: TcpListener) {
    loop {
        match socket.accept().await {
            Ok((stream, peer)) => host.with(|server, _| {
                server.take_connection(&host, listener, stream, peer);
            }),
            Err(why) => {
                tracing::warn!(listener, %why, "a connection to forward was not taken");
                tokio::time::sleep(AGAIN).await;
            }
        }
    }
}

impl Server {
    /// `client` says that it listens itself.
    pub(super) fn announce_listener(
        &mut self,
        client: u32,
        spec: ForwardSpec,
    ) -> Result<ForwardListener, CallFailed> {
        if spec.listen_host.is_empty() || !spec.names_a_target() {
            return Err(refused("it has to say where it listens, and for what"));
        }
        let listener = Listener {
            client,
            direction: ForwardDirection::Local,
            spec,
            since_ms: phux_resource::now_unix_ms(),
            traffic: None,
            stop: CancellationToken::new(),
        };
        self.keep_listener(listener, wire::ANNOUNCE)
    }

    pub(super) fn listed(&self) -> Vec<ForwardListener> {
        let all = self.forwards.listeners.iter();
        all.map(|(id, one)| self.as_listed(*id, one)).collect()
    }

    fn as_listed(&self, id: u64, one: &Listener) -> ForwardListener {
        let name = self.clients.get(&one.client).map(|one| one.name.as_str());
        let name = shorten(name.unwrap_or_default(), MAX_FORWARD_CLIENT_NAME_BYTES);
        let active = |traffic: &Traffic| Rc::strong_count(&traffic.open) - 1;
        ForwardListener {
            id,
            direction: one.direction,
            client_id: one.client.into(),
            client_name: name.to_owned(),
            spec: one.spec.clone(),
            since_ms: one.since_ms,
            traffic: one.traffic.as_ref().map(|traffic| ForwardTraffic {
                active: u32::try_from(active(traffic)).unwrap_or(u32::MAX),
                to_target: traffic.came.get(),
                from_target: traffic.went.get(),
            }),
        }
    }

    /// Whether `client` may have one more. One that was ended counts until the
    /// client has heard of it.
    fn has_room_to_listen(&mut self, client: u32) -> Result<(), CallFailed> {
        let held = self.held(client);
        let held = held.ok_or_else(|| refused("its client left"))?;
        let is_end = |news: &&wire::News| matches!(news, wire::News::Stopped { .. });
        let ended = held.news.borrow().iter().filter(is_end).count();
        let all = &self.forwards.listeners;
        let its = all.values().filter(|one| one.client == client).count();
        if its + ended >= MAX_FORWARD_LISTENERS_PER_CONNECTION {
            let most = MAX_FORWARD_LISTENERS_PER_CONNECTION;
            return Err(refused(format!(
                "this client has {most} listeners; stop one"
            )));
        }
        if all.len() >= MAX_FORWARD_LISTENERS {
            let most = MAX_FORWARD_LISTENERS;
            return Err(refused(format!("this server has {most} listeners already")));
        }
        Ok(())
    }

    fn keep_listener(
        &mut self,
        listener: Listener,
        method: &str,
    ) -> Result<ForwardListener, CallFailed> {
        if !listener.spec.fits() {
            return Err(refused("the name of a host is not that long"));
        }
        self.has_room_to_listen(listener.client)?;
        self.forwards.last += 1;
        let id = self.forwards.last;
        let detail = json!({
            "client": listener.client,
            "listener": id,
            "direction": listener.direction.name(),
        });
        let by = self.clients.get(&listener.client);
        let at = listener.at();
        record(
            by,
            Kind::ForwardListen,
            method,
            &at,
            Outcome::Allowed,
            detail,
        );
        let listed = self.as_listed(id, &listener);
        self.forwards.listeners.insert(id, listener);
        Ok(listed)
    }

    /// `client` ends a listener, and whoever has that hears of it.
    pub(super) fn stop_listener(&mut self, client: u32, id: u64) -> Result<(), CallFailed> {
        let of = self.forwards.listeners.get(&id).map(|one| one.client);
        let of = of.ok_or_else(|| refused(format!("no listener {id}")))?;
        if !self.is_same_or_owner(client, of) {
            return Err(refused(
                "only the owner stops the listener of another device",
            ));
        }
        self.end_listener(client, id, "stopped");
        if of != client
            && let Some(held) = self.held(of)
        {
            held.tell(wire::News::Stopped { listener: id });
        }
        Ok(())
    }

    pub(super) fn end_listeners_of(&mut self, client: u32) {
        let all = self.forwards.listeners.iter();
        let its = all.filter(|(_, one)| one.client == client);
        let its: Vec<u64> = its.map(|(id, _)| *id).collect();
        for id in its {
            self.end_listener(client, id, "disconnected");
        }
    }

    fn end_listener(&mut self, by: u32, id: u64, why: &str) {
        let Some(listener) = self.forwards.listeners.remove(&id) else {
            return;
        };
        listener.stop.cancel();
        let detail = json!({
            "client": by,
            "owner": listener.client,
            "listener": id,
            "direction": listener.direction.name(),
            "reason": why,
        });
        let by = self.clients.get(&by);
        let at = listener.at();
        record(
            by,
            Kind::ForwardStop,
            wire::STOP,
            &at,
            Outcome::Allowed,
            detail,
        );
    }

    /// Somebody connected to a listener. It is closed at once when its client
    /// has too many open.
    fn take_connection(&mut self, host: &Host, id: u64, stream: TcpStream, peer: SocketAddr) {
        if let Err(why) = MachinePolicy::read().address(true, Some(peer.ip())) {
            tracing::warn!(%why, "a connection to forward was refused");
            return;
        }
        let Some(listener) = self.forwards.listeners.get(&id) else {
            return;
        };
        let (client, at) = (listener.client, listener.at());
        let traffic = listener.traffic.clone();
        let Some(held) = self.held(client) else {
            return;
        };
        let opened = held.seat().and_then(|seat| {
            let open = Open::new(stream.into(), at.clone(), seat, traffic);
            self.keep_open(host, client, open)
        });
        let detail = json!({
            "client": client,
            "listener": id,
            "forward": opened,
            "peer_port": peer.port(),
            "reason": opened.is_none().then_some("full"),
        });
        let outcome = if opened.is_some() {
            Outcome::Allowed
        } else {
            Outcome::Denied
        };
        let by = self.clients.get(&client);
        record(by, Kind::ForwardOpen, wire::LISTEN, &at, outcome, detail);
        if let Some(opened) = opened {
            held.tell(wire::News::Accepted {
                listener: id,
                id: opened,
            });
        }
    }
}
