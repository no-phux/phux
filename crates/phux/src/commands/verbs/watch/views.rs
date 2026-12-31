//! What clients show, for `phux watch --clients`.

use std::collections::BTreeMap;

use phux_protocol::v2::{BlockRef, Change, ClientLine, Kept, SessionKey, TabKey};

use super::lines::{Known, Line};
use crate::commands::verbs::clients::{Viewing, client_json};
use crate::output::quoted;

/// What is told of a client.
pub(super) const OF_CLIENT: &[&str] = &["client-view-changed"];

/// The clients that are there, and what was last told of each.
#[derive(Default)]
pub(super) struct Views {
    now: BTreeMap<u32, Kept<ClientLine>>,
    told: BTreeMap<u32, Kept<ClientLine>>,
    /// The first reading is over. Only then is there news.
    has_begun: bool,
}

impl Views {
    /// Everything is read again.
    pub(super) fn begin(&mut self) {
        self.now.clear();
    }

    /// Some of those there are. A reading can come in several parts.
    pub(super) fn read(&mut self, clients: &[Kept<ClientLine>]) {
        let clients = clients.iter().map(|line| (line.client.id, line.clone()));
        self.now.extend(clients);
    }

    pub(super) fn hear(&mut self, change: Option<&Change>) {
        match change {
            Some(Change::Client(line)) => {
                self.now.insert(line.client.id, line.clone());
            }
            Some(Change::ClientGone { client }) => {
                self.now.remove(client);
            }
            _ => {}
        }
    }

    /// Those that show something else than was told last. One that left shows
    /// nothing. Another name of the same session is no news.
    pub(super) fn news(&mut self, known: &Known) -> Vec<Line> {
        let mut had = std::mem::replace(&mut self.told, self.now.clone());
        if !std::mem::replace(&mut self.has_begun, true) {
            return Vec::new();
        }
        let mut lines = Vec::new();
        for (id, line) in &self.now {
            let had = had.remove(id);
            if had.as_deref().and_then(shown) != shown(line) {
                lines.push(changed(line, known.viewing(line).as_ref()));
            }
        }
        let left = had.values().filter(|line| shown(line).is_some());
        lines.extend(left.map(|line| changed(line, None)));
        lines
    }
}

type Shown = (SessionKey, Option<TabKey>, Option<BlockRef>);

fn shown(line: &ClientLine) -> Option<Shown> {
    Some((line.session?, line.tab, line.block))
}

fn changed(line: &ClientLine, viewing: Option<&Viewing>) -> Line {
    let shows = viewing.map_or_else(
        || " nothing".to_owned(),
        |at| {
            let session = at.session.as_deref().map_or_default(quoted);
            format!(" {session} {}", at.pane.as_deref().unwrap_or_default())
        },
    );
    let id = line.client.id;
    let human = format!("client {id}\t{}{}", OF_CLIENT[0], shows.trim_end());
    Line::of_client(OF_CLIENT[0], human, client_json(line, viewing))
}
