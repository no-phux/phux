//! Connection inbox draining, confirmation tracking, and catalog delivery.

#[cfg(test)]
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use opencode_kit::client::Incoming;
use phux_protocol::ids::ResourceId;

use super::catalog::Catalog;
use super::conn::{Heard, Stop};
use super::{Delivery, Live};
use crate::features::opencode::why::Why;

impl Live {
    /// Active connection generation for `id` when it is the sole distinct
    /// OpenCode URL open across shown panes (cheap pre-check avoiding per-poll
    /// `Server` clones and `Arc` allocations).
    pub(in crate::features::opencode) fn media_conn_generation(
        &self,
        id: &ResourceId,
    ) -> Option<u64> {
        let mut sole: Option<&str> = None;
        for pane in self.panes.values() {
            if let super::Reach::Open { url } = &pane.reach {
                match sole {
                    None => sole = Some(url.as_str()),
                    Some(prev) if prev == url.as_str() => {}
                    Some(_) => return None,
                }
            }
        }
        let url = sole?;
        if self.url(id) != Some(url) {
            return None;
        }
        let conn = self.conns.get(url)?;
        conn.has_server().then_some(conn.generation)
    }

    /// Connection-scoped media ref fetcher for `id`, tagged with its
    /// connection generation so `ViewState::media` installs it once per conn.
    /// Returns `None` when multiple distinct OpenCode URLs are open at once so
    /// the shared media store cannot route one pane's ref to another endpoint.
    pub(in crate::features::opencode) fn media_fetcher(
        &self,
        id: &ResourceId,
    ) -> Option<(u64, session_view::images::Fetch)> {
        let generation = self.media_conn_generation(id)?;
        let url = self.url(id)?;
        let conn = self.conns.get(url)?;
        Some((generation, conn.media_fetcher()?))
    }

    /// Read the pickers' catalog for `directory` on pane `id`'s connection,
    /// unless a read is under way. True when one is under way now.
    pub(in crate::features::opencode) fn read_catalog(
        &mut self,
        id: &ResourceId,
        directory: &str,
    ) -> bool {
        let Some(url) = self.url(id).map(str::to_owned) else {
            return false;
        };
        self.conns
            .get_mut(&url)
            .is_some_and(|conn| conn.read_catalog(directory))
    }

    /// The catalogs that landed since the last look, each with the URL and
    /// generation of the connection that read it.
    pub(in crate::features::opencode) fn catalogs(&mut self) -> Vec<(String, u64, Catalog)> {
        let mut landed = Vec::new();
        for (url, conn) in &mut self.conns {
            while let Ok(catalog) = conn.catalogs.1.try_recv() {
                conn.reading.remove(&catalog.directory);
                landed.push((url.clone(), conn.generation, catalog));
            }
        }
        landed
    }

    /// What arrived since the last drain, each with the sessions its
    /// connection follows. A refused password, or a session OpenCode
    /// doesn't have, stops its panes. Confirmed stream opens or reads reset
    /// the pane's backoff ladder.
    pub(in crate::features::opencode) fn drain(&mut self, now: Instant) -> Vec<Delivery> {
        let mut heard = Vec::new();
        let mut stops = Vec::new();
        let mut confirmed_urls = Vec::new();
        let mut confirmed_sessions = Vec::new();
        for (url, conn) in &mut self.conns {
            if conn.auth_rejected.swap(false, Ordering::AcqRel) {
                stops.push((url.clone(), conn.generation, Stop::Conn, Why::Rejected));
            }
            while let Ok(m) = conn.inbox.try_recv() {
                match conn.hear(&m, now) {
                    Heard::Drop => continue,
                    Heard::Stop(stop, why) => {
                        stops.push((url.clone(), conn.generation, stop, why));
                    }
                    Heard::Forward => {}
                }
                record_confirmation(
                    &m,
                    url,
                    conn.generation,
                    &mut confirmed_urls,
                    &mut confirmed_sessions,
                );
                // Keep the routing snapshot through stop_where without copying
                // every session ID for every streamed text delta.
                heard.push((m, Arc::clone(&conn.sessions), conn.generation));
            }
        }
        self.apply_confirmations(&confirmed_urls, &confirmed_sessions);
        for (url, generation, stop, why) in stops {
            self.stop_where(&url, generation, &stop, &why, now);
        }
        heard
    }

    fn apply_confirmations(
        &mut self,
        confirmed_urls: &[(String, u64)],
        confirmed_sessions: &[(String, u64, String)],
    ) {
        for (url, generation) in confirmed_urls {
            for pane in self.panes.values_mut() {
                if pane.reach.follows(url, *generation) {
                    pane.tries = 0;
                }
            }
        }
        for (url, generation, session) in confirmed_sessions {
            for pane in self.panes.values_mut() {
                if pane.reach.follows(url, *generation) && &pane.native == session {
                    pane.tries = 0;
                }
            }
        }
    }

    /// Stop each open pane `stop` names.
    fn stop_where(&mut self, url: &str, generation: u64, stop: &Stop, why: &Why, now: Instant) {
        let ids: Vec<ResourceId> = self
            .panes
            .iter()
            .filter(|(_, pane)| pane.reach.follows(url, generation))
            .filter(|(_, pane)| match stop {
                Stop::Conn => true,
                Stop::Session(session) => *session == pane.native,
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            self.stop(&id, why.clone(), now);
        }
    }

    /// Where a test answers the catalog reads on the connection to `url`,
    /// and the directories asked for so far.
    #[cfg(test)]
    pub(in crate::features::opencode) fn catalog_lane(
        &self,
        url: &str,
    ) -> (std::sync::mpsc::Sender<Catalog>, Vec<String>) {
        let conn = self.conns.get(url).expect("a connection");
        (
            conn.catalogs.0.clone(),
            conn.reading.iter().cloned().collect(),
        )
    }

    /// Open pane `id` on a connection to `url` whose lanes the test holds:
    /// what the window writes, and what OpenCode says.
    #[cfg(test)]
    pub(in crate::features::opencode) fn plug(
        &mut self,
        id: &ResourceId,
        url: &str,
    ) -> (
        std::sync::mpsc::Receiver<opencode_kit::client::Write>,
        std::sync::mpsc::Sender<Incoming>,
    ) {
        let (_, writes, said) = self.plug_with_reqs(id, url);
        (writes, said)
    }

    #[cfg(test)]
    pub(in crate::features::opencode) fn plug_with_reqs(
        &mut self,
        id: &ResourceId,
        url: &str,
    ) -> (
        std::sync::mpsc::Receiver<opencode_kit::client::Request>,
        std::sync::mpsc::Receiver<opencode_kit::client::Write>,
        std::sync::mpsc::Sender<Incoming>,
    ) {
        let pane = self.panes.get_mut(id).expect("a shown pane");
        let native = pane.native.clone();
        pane.reach = super::Reach::Open {
            url: url.to_owned(),
        };
        self.ever_authorized.insert((id.clone(), native.clone()));
        let sessions = HashSet::from([native]);
        self.next_conn += 1;
        let (conn, reqs, writes, said) = super::conn::plugged_with_reqs(self.next_conn, sessions);
        self.conns.insert(url.to_owned(), conn);
        (reqs, writes, said)
    }

    /// Whether any connection, and so any credential, is held.
    #[cfg(test)]
    pub(in crate::features::opencode) fn holds_credential(&self) -> bool {
        !self.conns.is_empty()
    }

    /// Count and drain any raw queued answers sitting in per-pane answer channels.
    #[cfg(test)]
    pub(in crate::features::opencode) fn drain_queued_answers(&self) -> usize {
        self.asks
            .values()
            .map(|(_, _, rx)| rx.try_iter().count())
            .sum()
    }
}

fn record_confirmation(
    m: &Incoming,
    url: &str,
    generation: u64,
    urls: &mut Vec<(String, u64)>,
    sessions: &mut Vec<(String, u64, String)>,
) {
    match m {
        Incoming::Opened | Incoming::Reconnected => {
            urls.push((url.to_owned(), generation));
        }
        Incoming::Messages { session, .. } => {
            sessions.push((url.to_owned(), generation, session.clone()));
        }
        Incoming::Info(info) => {
            sessions.push((url.to_owned(), generation, info.id.to_string()));
        }
        _ => {}
    }
}
