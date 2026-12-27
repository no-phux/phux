//! The same for a computer over protocol 2. The server counts for itself once
//! the app is gone; this is what the phone knows as it leaves.

use phux_client_core::blocks::{Activity, State, card, rows};
use phux_core::block::Open;

use super::{INBOX, Inputs, Presence, ROWS, Row, approval_row, headline};
use crate::desk::Desk;
use crate::two::Two;
use crate::two::inbox::waiting;

impl Desk {
    /// Tell the server where to say what waits once this app is closed. It
    /// is forgotten with the connection, so each new one hears it.
    fn write_live_to_two(&mut self) {
        let host = self.machines.current.clone();
        let host = host.unwrap_or_else(|| "phux".to_owned());
        let Some(came) = self.paired_two().map(Two::came) else {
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
        if self.two_goes_away(&device, to)
            && let Some(live) = self.native.as_mut().and_then(|n| n.live.as_mut())
        {
            live.written = connection;
        }
    }

    /// The presence, when it may have moved since the host last took it.
    pub(super) fn take_presence_of_two(&mut self) -> Option<Presence> {
        if !self.paired_two().is_some_and(Two::is_here) {
            return None;
        }
        self.write_live_to_two();
        let two = self.paired_two()?;
        let inputs = Inputs {
            marks: two.read(),
            listed: 0,
        };
        let last = self.native.as_ref()?.presence;
        if last == Some(inputs) {
            return None;
        }
        let host = self.machines.current.clone().unwrap_or_default();
        let presence = presence(two, host);
        self.native.as_mut()?.presence = Some(inputs);
        Some(presence)
    }
}

/// What works is known only of the sessions that this phone reads.
fn presence(two: &Two, host: String) -> Presence {
    let works = State::Running(Open::Known(Activity::Working));
    let working = two.computer.records(|records| {
        let blocks = records.followed().flat_map(|view| {
            let rows = rows(view).into_iter();
            rows.map(move |row| card(view, row.block))
        });
        blocks.filter(|card| card.state == works).count()
    });
    let waits = usize::try_from(two.needs_you()).unwrap_or(usize::MAX);
    let approvals = two.approvals.list().iter().map(approval_row);
    let asks = waiting(&two.computer).into_iter().map(|item| Row {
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
