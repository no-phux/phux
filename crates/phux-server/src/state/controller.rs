//! The `phux.controller/v1` record: which connection last typed into a
//! Terminal (`docs/building.md#who-is-typing`).

use phux_protocol::caps::ClientPlatform;
use phux_protocol::ids::ResourceId as WireResourceId;
use phux_protocol::wire::frame::{
    AUTH_ROUTE_LOOPBACK_QUIC, AUTH_ROUTE_LOOPBACK_WEBTRANSPORT, AUTH_ROUTE_LOOPBACK_WS,
    AUTH_ROUTE_UDS, RESOURCE_CONTROLLER_KEY, Scope,
};

use super::{ClientId, ServerState};

/// What a typed key or paste does to the pane's input line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Line {
    /// Leaves typed text pending: a character, a paste.
    Opens,
    /// Submits or abandons it: Enter, `C-c`.
    Closes,
    /// Neither, like an arrow key.
    Keeps,
}

/// The last key or paste an attached client typed into a Terminal.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Typing {
    at: std::time::Instant,
    by: ClientId,
    /// Text was typed since the last Enter (or `C-c`): a line is pending.
    line_open: bool,
}

impl ServerState {
    /// Remember the platform `client_id`'s `HELLO` reported, if any.
    pub fn set_client_platform(&mut self, client_id: ClientId, platform: Option<ClientPlatform>) {
        if let Some(platform) = platform {
            self.clients.client_platforms.insert(client_id, platform);
        }
    }

    /// `{ "client", "client_name" }` plus `"platform"` when `client`'s
    /// `HELLO` reported one: who a server-owned record names.
    pub(super) fn client_record(&self, client: ClientId) -> serde_json::Value {
        let mut record = serde_json::json!({
            "client": crate::runtime::wire_client(client).get(),
            "client_name": self.client_name(client),
        });
        if let Some(platform) = self.clients.client_platforms.get(&client) {
            record["platform"] = platform.as_str().into();
        }
        record
    }

    /// `client` typed (a key or a paste) into the local `terminal`. Publishes
    /// the record only when the typing connection changed, so the per-key
    /// cost is one map lookup.
    // ponytail: on a satellite the typing connection is the hub's link, so
    // the record names the hub, not the person's device. Carrying the origin
    // through the hub needs a field on the hub link.
    pub(crate) fn note_controller(&mut self, terminal: &WireResourceId, client: ClientId) {
        if self.idspace.resource_from_wire(terminal).is_none()
            || self.clients.controllers.get(terminal) == Some(&client)
        {
            return;
        }
        let Some(route) = crate::runtime::route_for(self, client) else {
            return;
        };
        let local = [
            AUTH_ROUTE_UDS,
            AUTH_ROUTE_LOOPBACK_QUIC,
            AUTH_ROUTE_LOOPBACK_WS,
            AUTH_ROUTE_LOOPBACK_WEBTRANSPORT,
        ]
        .contains(&route);
        let mut record = self.client_record(client);
        record["route"] = route.into();
        record["remote"] = (!local).into();
        self.clients.controllers.insert(terminal.clone(), client);
        self.metadata_set(
            &Scope::Resource(terminal.clone()),
            RESOURCE_CONTROLLER_KEY,
            record.to_string().into_bytes(),
        );
    }

    /// `client`, attached, typed into `terminal`, doing `line` to its
    /// input line.
    pub(crate) fn note_typing(&mut self, terminal: &WireResourceId, client: ClientId, line: Line) {
        if self.idspace.resource_from_wire(terminal).is_none() {
            return;
        }
        let open = self
            .clients
            .typing
            .get(terminal)
            .is_some_and(|t| t.line_open);
        self.clients.typing.insert(
            terminal.clone(),
            Typing {
                at: std::time::Instant::now(),
                by: client,
                line_open: match line {
                    Line::Opens => true,
                    Line::Closes => false,
                    Line::Keeps => open,
                },
            },
        );
    }

    /// Whether no attached client has typed into `terminal` for `quiet` and
    /// no typed line is pending: the `APPLY_INPUT.quiet_ms` gate.
    pub(crate) fn input_quiet(
        &self,
        terminal: &WireResourceId,
        quiet: std::time::Duration,
    ) -> bool {
        self.clients
            .typing
            .get(terminal)
            .is_none_or(|t| !t.line_open && t.at.elapsed() >= quiet)
    }

    /// Withdraw every record naming `client`, whose connection closed.
    pub(super) fn clear_controller(&mut self, client: ClientId) {
        // A line left pending stays until the pane is reaped: its text is still
        // in the pane.
        self.clients
            .typing
            .retain(|_, typing| typing.by != client || typing.line_open);
        let mut gone = Vec::new();
        self.clients.controllers.retain(|terminal, holder| {
            let keep = *holder != client;
            if !keep {
                gone.push(terminal.clone());
            }
            keep
        });
        for terminal in gone {
            self.metadata_delete(&Scope::Resource(terminal), RESOURCE_CONTROLLER_KEY);
        }
    }
}
