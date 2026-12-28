//! The same for a computer over protocol 2. The server counts for itself once
//! the app is gone; this is what the phone knows as it leaves.

use phux_client_core::blocks::{Activity, State, card, rows};
use phux_core::block::Open;

use super::{INBOX, Inputs, Presence, ROWS, Row, approval_row, headline};
use crate::desk::Desk;
use crate::server::Server;
use crate::server::inbox::waiting;

impl Desk {
    /// Tell the server where to say what waits once this app is closed. It
    /// is forgotten with the connection, so each new one hears it.
    fn write_live_to_server(&mut self) {
        let host = self.machines.current.clone();
        let host = host.unwrap_or_else(|| "phux".to_owned());
        let Some(came) = self.paired_server().map(Server::came) else {
            return;
        };
        let Some(live) = self.native.as_ref().and_then(|n| n.live.as_ref()) else {
            return;
        };
        let connection = Some((0, came));
        if live.written == connection {
            return;
        }
        let (device, to) = (live.device.clone(), live.to(&host));
        if self.server_goes_away(&device, to)
            && let Some(live) = self.native.as_mut().and_then(|n| n.live.as_mut())
        {
            live.written = connection;
        }
    }

    /// The presence, when it may have moved since the host last took it.
    pub(super) fn take_presence_of_server(&mut self) -> Option<Presence> {
        if !self.paired_server().is_some_and(Server::is_here) {
            return None;
        }
        self.write_live_to_server();
        let server = self.paired_server()?;
        let inputs = Inputs {
            marks: server.read(),
            listed: 0,
        };
        let last = self.native.as_ref()?.presence;
        if last == Some(inputs) {
            return None;
        }
        let host = self.machines.current.clone().unwrap_or_default();
        let presence = presence(server, host);
        self.native.as_mut()?.presence = Some(inputs);
        Some(presence)
    }
}

/// What works is known only of the sessions that this phone reads.
fn presence(server: &Server, host: String) -> Presence {
    let works = State::Running(Open::Known(Activity::Working));
    let working = server.computer.records(|records| {
        let blocks = records.followed().flat_map(|view| {
            let rows = rows(view).into_iter();
            rows.map(move |row| card(view, row.block))
        });
        blocks.filter(|card| card.state == works).count()
    });
    let waits = usize::try_from(server.needs_you()).unwrap_or(usize::MAX);
    let approvals = server.approvals.list().iter().map(approval_row);
    let asks = waiting(&server.computer).into_iter().map(|item| Row {
        title: item.who,
        detail: item.place,
        state: "needs_you",
        link: INBOX.to_owned(),
    });
    Presence {
        waiting: waits,
        working,
        headline: headline(waits, working),
        host,
        rows: approvals.chain(asks).take(ROWS).collect(),
    }
}
