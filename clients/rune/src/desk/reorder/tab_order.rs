//! A tab dropped in the strip takes its new place at once, as a dropped
//! session does: the strip shows the order this window wrote until the
//! server's arrangement says the same, or [`ECHO_PATIENCE`] passes (a
//! write refused or lost never echoes, and the server's order comes back).
//! The drop moves the tab and clears its lift in one commit, so it slides
//! on from where it was let go rather than back to where it was taken.

use std::time::Instant;

use phux_client_runtime::Client;

use super::{ECHO_PATIENCE, Reorder};
use crate::desk::{Desk, Tab};

impl Reorder {
    /// Order `tabs`, as the arrangement lists them, as this window last
    /// moved them while that waits for the server. The arrangement's own
    /// order settles it; tabs coming or going are newer news, and win.
    pub(crate) fn hold_tab_order(&mut self, tabs: &mut [Tab]) {
        let Some((order, at)) = &self.written_tabs else {
            return;
        };
        let heard: Vec<[u8; 16]> = tabs.iter().map(|tab| tab.id).collect();
        let same_tabs = heard.len() == order.len() && heard.iter().all(|id| order.contains(id));
        if heard == *order || !same_tabs || at.elapsed() >= ECHO_PATIENCE {
            self.written_tabs = None;
            return;
        }
        tabs.sort_by_key(|tab| order.iter().position(|id| *id == tab.id));
    }

    /// A tab order written here that waited too long goes. True when it did.
    fn give_up_tabs(&mut self) -> bool {
        (self.written_tabs)
            .take_if(|(_, at)| at.elapsed() >= ECHO_PATIENCE)
            .is_some()
    }
}

fn move_in_list(list: &mut Vec<Tab>, from: [u8; 16], to: [u8; 16]) -> bool {
    let at = |id| list.iter().position(|tab| tab.id == id);
    let (Some(a), Some(b)) = (at(from), at(to)) else {
        return false;
    };
    let tab = list.remove(a);
    list.insert(b, tab);
    true
}

impl Desk {
    /// Show a successful submission now, without touching the active strip.
    /// The next inventory refresh reconciles against that session's replica.
    pub(super) fn background_tab_moved(
        &mut self,
        owner: phux_protocol::ids::SessionKey,
        from: [u8; 16],
        to: [u8; 16],
    ) {
        let Some(topology) = &self.connection.topology else {
            return;
        };
        let Some(session) = topology.sessions.iter().find(|s| s.key == Some(owner)) else {
            return;
        };
        if let Some(tabs) = self.connection.tabs.by_session.get_mut(&session.id) {
            move_in_list(tabs, from, to);
        }
    }

    /// The strip shows tab `from` where `to` stood, ahead of the server.
    pub(super) fn tab_moved_here(&mut self, from: [u8; 16], to: [u8; 16]) {
        let list = &mut self.connection.tabs.list;
        if !move_in_list(list, from, to) {
            return;
        }
        let order = list.iter().map(|tab| tab.id).collect();
        self.connection.reorder.written_tabs = Some((order, Instant::now()));
        if let Some(session) = self.displayed_session() {
            let tabs = &mut self.connection.tabs;
            tabs.by_session.insert(session, tabs.list.clone());
        }
        self.refresh_tab_drop_rects();
    }

    /// The server's tab order again, once a written one stops waiting.
    /// True when the strip changed.
    pub(super) fn give_up_tab_order(&mut self, client: &Client) -> bool {
        if !self.connection.reorder.give_up_tabs() {
            return false;
        }
        let listed = self.listed_resources();
        self.sync_tabs(client, &listed);
        true
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::super::{ECHO_PATIENCE, Reorder};
    use crate::desk::Tab;

    fn tabs(ids: &[u8]) -> Vec<Tab> {
        (ids.iter())
            .map(|&i| Tab {
                stacked: Vec::new(),
                locked: false,
                id: [i; 16],
                name: i.to_string(),
                resources: Vec::new(),
                active: i == 1,
            })
            .collect()
    }

    fn ids(tabs: &[Tab]) -> Vec<u8> {
        tabs.iter().map(|tab| tab.id[0]).collect()
    }

    fn written(order: &[u8]) -> Reorder {
        Reorder {
            written_tabs: Some((order.iter().map(|&i| [i; 16]).collect(), Instant::now())),
            ..Reorder::default()
        }
    }

    #[test]
    fn a_written_tab_order_shows_until_the_server_says_the_same() {
        let mut reorder = written(&[2, 1, 3]);
        let mut heard = tabs(&[1, 2, 3]);
        reorder.hold_tab_order(&mut heard);
        assert_eq!(ids(&heard), [2, 1, 3], "ahead of the echo");
        assert!(heard[1].active, "each tab keeps what it was");
        let mut echoed = tabs(&[2, 1, 3]);
        reorder.hold_tab_order(&mut echoed);
        assert!(reorder.written_tabs.is_none(), "the echo settles it");
        let mut later = tabs(&[1, 2, 3]);
        reorder.hold_tab_order(&mut later);
        assert_eq!(ids(&later), [1, 2, 3], "then the server's order rules");
    }

    #[test]
    fn a_tab_coming_or_going_or_a_lost_write_gives_the_servers_order_back() {
        let mut reorder = written(&[2, 1, 3]);
        let mut closed = tabs(&[1, 3]);
        reorder.hold_tab_order(&mut closed);
        assert_eq!(ids(&closed), [1, 3]);
        assert!(reorder.written_tabs.is_none(), "newer news wins");
        let mut reorder = written(&[2, 1]);
        assert!(!reorder.give_up_tabs(), "still waiting");
        if let Some((_, at)) = reorder.written_tabs.as_mut() {
            *at = Instant::now()
                .checked_sub(ECHO_PATIENCE + Duration::from_millis(1))
                .unwrap_or(*at);
        }
        assert!(reorder.give_up_tabs(), "never echoed");
        let mut heard = tabs(&[1, 2]);
        reorder.hold_tab_order(&mut heard);
        assert_eq!(ids(&heard), [1, 2]);
    }
}
