//! Connection inbox draining, confirmation tracking, and catalog delivery.

use std::sync::Arc;
use std::time::Instant;

use opencode_kit::client::Incoming;
use phux_protocol::ids::ResourceId;

use super::catalog::Catalog;
use super::conn::{Heard, Stop};
use super::{Delivery, Live};
use crate::features::opencode::why::Why;

impl Live {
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

    /// The catalogs that landed since the last look, each with the URL of
    /// the connection that read it.
    pub(in crate::features::opencode) fn catalogs(&mut self) -> Vec<(String, Catalog)> {
        let mut landed = Vec::new();
        for (url, conn) in &mut self.conns {
            while let Ok(catalog) = conn.catalogs.1.try_recv() {
                conn.reading.remove(&catalog.directory);
                landed.push((url.clone(), catalog));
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
            sessions.push((url.to_owned(), generation, info.id.clone()));
        }
        _ => {}
    }
}
