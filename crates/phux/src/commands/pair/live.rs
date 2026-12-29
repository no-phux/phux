//! What the running server is listening on, as `phux pair` asks it before
//! minting (see [`super`]).

use std::net::SocketAddr;
use std::path::Path;

/// The remote listeners the running server reports bound: what a credential
/// minted now can actually authenticate against.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct LiveListeners {
    /// The bound wss listener's address.
    pub(super) wss: Option<String>,
    /// The bound QUIC listener's address.
    pub(super) quic: Option<String>,
    /// Where QUIC is open right now. It is not `quic` while phux 1.x has that
    /// port and another stands in for it.
    pub(super) quic_now: Option<String>,
}

impl LiveListeners {
    /// Open where they are configured.
    #[cfg(test)]
    pub(super) fn at(wss: Option<&str>, quic: Option<&str>) -> Self {
        Self {
            wss: wss.map(str::to_owned),
            quic: quic.map(str::to_owned),
            quic_now: quic.map(str::to_owned),
        }
    }

    /// The wss bind as a socket address, when it parses as one.
    pub(super) fn wss_addr(&self) -> Option<SocketAddr> {
        self.wss.as_deref().and_then(|addr| addr.parse().ok())
    }

    /// The QUIC bind as a socket address, when it parses as one.
    pub(super) fn quic_addr(&self) -> Option<SocketAddr> {
        self.quic.as_deref().and_then(|addr| addr.parse().ok())
    }

    /// Where QUIC is open right now, when it parses as a socket address.
    pub(super) fn quic_now_addr(&self) -> Option<SocketAddr> {
        self.quic_now.as_deref().and_then(|addr| addr.parse().ok())
    }
}

/// Why asking the server which listeners are bound did not yield one.
#[derive(Debug)]
pub(super) enum ListenerQueryError {
    /// The server could not be asked. The string is the refusal to print.
    Unavailable(String),
    /// The server answered, and nothing is bound. `disabled` names each
    /// unhealthy row (`transport at addr disabled (reason)`).
    Unbound { disabled: Vec<String> },
}

/// Ask the server on `socket` which remote listeners it has bound.
pub(super) fn query_live_listeners(socket: &Path) -> Result<LiveListeners, ListenerQueryError> {
    let runtime = crate::commands::build_cli_runtime().map_err(|err| {
        ListenerQueryError::Unavailable(format!(
            "could not build a runtime to ask the server: {err}"
        ))
    })?;
    let heard = runtime
        .block_on(crate::commands::listening::listening(socket))
        .map_err(|err| ListenerQueryError::Unavailable(no_live_server(socket, &err)))?;
    live_listeners(heard.report.as_ref())
}

/// The refusal when the server could not be asked at all.
pub(super) fn no_live_server(socket: &Path, err: &phux_client::attach::AttachError) -> String {
    let reason = match err {
        _ if let Some(what) = phux_config::socket::not_a_socket(socket) => what,
        err if err.is_no_server() => {
            format!("no server is running at {}", socket.display())
        }
        other => format!(
            "could not ask the server at {} what it is listening on: {other}",
            socket.display()
        ),
    };
    format!(
        "{reason}; a credential minted now would pair with nothing, so none was minted.\n  \
         start one that stays up (`phux service install`, or `phux server --ensure`), \
         then rerun `phux pair`; pass --socket PATH to pair with a server on another socket"
    )
}

/// The pure half of [`query_live_listeners`]: the bound rows of `report`, or
/// the unbound rows that explain why nothing is bound.
pub(super) fn live_listeners(
    report: Option<&phux_protocol::wire::RemoteListenersReport>,
) -> Result<LiveListeners, ListenerQueryError> {
    use phux_protocol::wire::RemoteListenerTransport;

    let bound = |transport| {
        let mut rows = report?.listeners.iter();
        rows.find(|slot| slot.transport == transport && slot.bound)
    };
    let bound_addr = |transport| {
        bound(transport)
            // A device keeps the address it is paired with, and finds the port
            // that stands in for it by itself.
            .map(|slot| slot.instead_of.as_ref().or(slot.addr.as_ref()))
            .map(|addr| addr.cloned().unwrap_or_default())
    };
    let live = LiveListeners {
        wss: bound_addr(RemoteListenerTransport::Wss),
        quic: bound_addr(RemoteListenerTransport::Quic),
        quic_now: bound(RemoteListenerTransport::Quic).and_then(|slot| slot.addr.clone()),
    };
    // A relay tunnel or an iroh endpoint is not a listener a direct link
    // can dial; they pair through `--relay-route` and `--iroh` instead.
    let listener = |slot: &&phux_protocol::wire::RemoteListenerSlot| {
        !matches!(
            slot.transport,
            RemoteListenerTransport::Relay | RemoteListenerTransport::Iroh
        )
    };
    let any_bound = report.is_some_and(|report| {
        report
            .listeners
            .iter()
            .filter(listener)
            .any(|slot| slot.bound)
    });
    if any_bound {
        return Ok(live);
    }
    let disabled = report.map_or_default(|report| {
        report
            .unhealthy()
            .filter(listener)
            .map(|slot| {
                format!(
                    "{} at {} {}",
                    slot.transport,
                    slot.addr.as_deref().unwrap_or("?"),
                    slot.unbound_label()
                )
            })
            .collect::<Vec<_>>()
    });
    Err(ListenerQueryError::Unbound { disabled })
}

#[cfg(test)]
mod tests {
    use phux_protocol::wire::{RemoteListenerSlot, RemoteListenerTransport, RemoteListenersReport};

    use super::{ListenerQueryError, live_listeners};

    /// A relay tunnel is not a listener a direct link can dial: a server
    /// reachable only through its relay has nothing for plain `phux pair`.
    #[test]
    fn a_relay_tunnel_alone_is_no_direct_listener() {
        let report = RemoteListenersReport::new()
            .with_listeners(vec![RemoteListenerSlot::relay_up("relay.example:4433")]);
        assert!(matches!(
            live_listeners(Some(&report)),
            Err(ListenerQueryError::Unbound { ref disabled }) if disabled.is_empty()
        ));
    }

    /// A device is paired with the port that stays. A machine that joins dials
    /// only what its ticket says, so that is the port open now.
    #[test]
    fn a_port_that_stands_in_is_where_quic_is_open_now() -> Result<(), ListenerQueryError> {
        let quic = RemoteListenerTransport::Quic;
        let (held, open) = ("100.64.0.2:8788", "100.64.0.2:8790");
        let report = RemoteListenersReport::new().with_listeners(vec![
            RemoteListenerSlot::waiting(quic, held, "in use"),
            RemoteListenerSlot::bound(quic, open).standing_in_for(held),
        ]);
        let live = live_listeners(Some(&report))?;
        assert_eq!(live.quic_addr(), held.parse().ok());
        assert_eq!(live.quic_now_addr(), open.parse().ok());
        Ok(())
    }
}
