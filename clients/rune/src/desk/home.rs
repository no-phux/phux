//! Which session the window selects. The client connects with no attach, so
//! a server with nothing to open still gives a working window; this picks
//! once the server's inventory is in, and again whenever the selected session
//! is gone.

use phux_client_runtime::Client;
use phux_client_runtime::control::{SessionDescriptor, Status, Topology};
use phux_protocol::ids::{AuthorityId, ResourceId, ResourceKey, SessionKey};

use super::{Desk, link};
use crate::prefs_value;

/// What the server offers to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Home {
    /// Select this existing session.
    Existing(String),
    /// The explicitly requested session does not exist yet.
    Missing(String),
    /// No session was named and the server has neither an Intake nor a session.
    Nothing,
}

/// The explicit request when it exists or is missing; else the Intake (named
/// by `inbox`); else the most recently created session that isn't the quick
/// terminal's.
pub(super) fn choose(requested: Option<&str>, topology: &Topology, inbox: Option<&str>) -> Home {
    if let Some(name) = requested.map(str::trim).filter(|name| !name.is_empty()) {
        return if topology.session_named(name).is_some() {
            Home::Existing(name.to_owned())
        } else {
            Home::Missing(name.to_owned())
        };
    }
    // Only a listed session can be selected on a live connection.
    if let Some(inbox) = inbox.filter(|name| topology.session_named(name).is_some()) {
        return Home::Existing(inbox.to_owned());
    }
    topology
        .sessions
        .iter()
        .filter(|session| session.name != super::quick::SESSION)
        .max_by_key(|session| (session.created_at_unix_secs, session.id))
        .map_or(Home::Nothing, |session| {
            Home::Existing(session.name.clone())
        })
}

/// Keys survive renames and server restarts, but belong to one authority.
#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Debug)]
pub(super) struct Place {
    session: SessionKey,
    resource: Option<ResourceKey>,
}

/// The session a reconnect returns to. A persistent key wins over a reused
/// name, and a key that's gone never falls back to the name.
fn returning<'a>(
    topology: &'a Topology,
    name: &str,
    key: Option<SessionKey>,
) -> Option<&'a SessionDescriptor> {
    key.map_or_else(
        || topology.session_named(name),
        |key| topology.session_keyed(&key),
    )
}

impl Desk {
    /// A separate atomic file per authority: a background window saving
    /// unrelated preferences must not undo the front window's selection.
    fn place_store(&self, authority: AuthorityId) -> Option<rune::prefs::Prefs> {
        let path = self
            .prefs
            .path()?
            .with_file_name(format!("place-{authority}.json"));
        Some(rune::prefs::Prefs::at(path))
    }

    pub(super) fn place_authority(&self, client: &Client) -> Option<AuthorityId> {
        client.with_control(|c| {
            let current = c.status() == Status::Attached
                && c.connection_epoch() == self.connection.view_epoch
                && c.server().map(|s| s.id.as_slice()) == self.connection.view_server.as_deref()
                && c.organization().is_live();
            current.then(|| c.organization().authority()).flatten()
        })
    }

    fn displayed_place(&self, client: &Client) -> Option<Place> {
        let entry = self.selected_entry(client)?;
        let session = entry.key?;
        let resource = match &self.connection.shown {
            Some(shown) => {
                let key = self
                    .connection
                    .topology
                    .as_ref()
                    .and_then(|t| t.pane(&shown.resource))
                    .filter(|p| p.session_id == entry.id)
                    .and_then(|p| p.key)
                    .or_else(|| {
                        self.connection
                            .resources
                            .entries
                            .get(&shown.resource)
                            .filter(|d| d.record.session == session)
                            .map(|d| d.record.key)
                    });
                Some(key?)
            }
            None if entry.members == 0 => None,
            None => return None,
        };
        Some(Place { session, resource })
    }

    pub(super) fn remember_place(&mut self, client: &Client) {
        if self.focused {
            self.save_displayed_place(client);
        }
    }

    fn save_displayed_place(&mut self, client: &Client) {
        if self.quick.is_some() || self.bare.is_some() {
            return;
        }
        // A terminal UI's session still on screen after its round trip (a
        // lost connection ended it early) is no place to come back to.
        let displayed = self.selected_entry(client).and_then(|entry| entry.key);
        if self.is_bare_session(displayed) {
            return;
        }
        let Some(place) = self.displayed_place(client) else {
            return;
        };
        let Some(authority) = self.place_authority(client) else {
            return;
        };
        if self.link.saved_place == Some((authority, place)) {
            return;
        }
        if self
            .link
            .place_retry_at
            .is_some_and(|at| at > std::time::Instant::now())
        {
            return;
        }
        if let Some(mut store) = self.place_store(authority)
            && prefs_value::get::<Place>(&store, "place") != Some(place)
            && prefs_value::set(&mut store, "place", &place).is_err()
        {
            self.link.place_retry_at =
                Some(std::time::Instant::now() + std::time::Duration::from_secs(1));
            return;
        }
        self.link.place_retry_at = None;
        self.link.saved_place = Some((authority, place));
    }

    pub(super) fn place_focus_changed(&mut self, focused: bool) {
        if self.focused == focused {
            return;
        }
        if focused {
            // Another window can write the same authority's file while this
            // one is in the background, even when our pane hasn't changed.
            self.link.saved_place = None;
            self.link.place_retry_at = None;
        }
        // On a focus edge the window is either taking or relinquishing
        // the front. UIKit may suspend before another frame.
        if let Some(client) = self.connection.client.clone() {
            self.save_displayed_place(&client);
        }
    }

    fn saved_place(&self, client: &Client) -> Option<(AuthorityId, Place)> {
        let authority = self.place_authority(client)?;
        if let Some(cached) = self
            .link
            .saved_place
            .filter(|(owner, _)| *owner == authority)
        {
            return Some(cached);
        }
        let store = self.place_store(authority)?;
        Some((authority, prefs_value::get::<Place>(&store, "place")?))
    }

    fn restore_place(&mut self, client: &Client, resuming: bool) -> bool {
        let Some((authority, place)) = self.saved_place(client) else {
            return false;
        };
        // A live window may have moved since its last foreground save.
        if self
            .link
            .home
            .as_ref()
            .is_some_and(|(_, key)| *key != Some(place.session))
        {
            return false;
        }
        // A previously visited computer has a keyed bookmark. Even if the
        // key is gone, never recreate or attach its old configured name.
        if resuming {
            self.launch.session = None;
        }
        let listed = self
            .connection
            .topology
            .as_ref()
            .and_then(|t| t.session_keyed(&place.session));
        let saved = (self.connection.wanted.is_none() && self.connection.shown.is_none())
            .then(|| self.saved_resource(client, authority, place))
            .flatten();
        if listed.is_none() || !self.select_home_key(client, &place.session, saved.as_ref()) {
            return false;
        }
        if let Some(id) = saved {
            self.want_automatic(id);
        }
        true
    }

    fn saved_resource(
        &self,
        client: &Client,
        authority: AuthorityId,
        place: Place,
    ) -> Option<ResourceId> {
        let live = client.with_control(|c| {
            let org = c.organization();
            let record = org.resource(&place.resource?)?;
            (org.authority() == Some(authority) && record.session == place.session)
                .then(|| record.live.clone())
                .flatten()
        })?;
        self.lists_resource(&live).then_some(live)
    }

    /// Select the session keyed `key`, opening `first` there (else what
    /// [`Self::hint_session_pane`] picks).
    fn select_home_key(
        &self,
        client: &Client,
        key: &SessionKey,
        first: Option<&ResourceId>,
    ) -> bool {
        let session = (self.connection.topology.as_ref())
            .and_then(|topology| topology.session_keyed(key))
            .map(|session| session.id);
        self.hint_session_pane(session, first);
        super::view_intent::select_keyed_session(
            client,
            self.connection.view_server.as_deref(),
            self.connection.view_epoch,
            key,
        )
    }

    fn select_home_named(&self, client: &Client, name: &str) -> bool {
        let session = (self.connection.topology.as_ref())
            .and_then(|topology| topology.session_named(name))
            .map(|session| session.id);
        self.hint_session_pane(session, None);
        self.connection.select_named_session(client, name)
    }

    /// Select a session when none is selected. True when that changed
    /// anything on screen.
    pub(super) fn settle_home(&mut self, client: &Client) -> bool {
        if self.connection.fleet_handoff.is_some() {
            return self.settle_fleet_handoff(client);
        }
        if !self.connection.owns_client(client) {
            return false;
        }
        if self.connection.status != Status::Attached {
            return false;
        }
        if self.settle_bare(client) {
            return true;
        }
        if self.link.creating.is_some() || self.link.uncertain_session.is_some() {
            return false;
        }
        self.settle_session(client)
    }

    fn settle_session(&mut self, client: &Client) -> bool {
        let Some(topology) = &self.connection.topology else {
            return false;
        };
        if let Some(key) = self.link.created {
            let Some(session) = topology
                .sessions
                .iter()
                .find(|session| session.key == Some(key))
            else {
                return false;
            };
            if client.selected_session() != Some(session.id) {
                return self.select_home_key(client, &key, None);
            }
        }
        let selected = client.selected_session();
        if let Some(session) = topology.sessions.iter().find(|s| Some(s.id) == selected) {
            if self.is_bare_session(session.key) {
                // Never where a reconnect returns: it ends with its window.
                return false;
            }
            self.link.home = Some((session.name.clone(), session.key));
            self.link.home_authority = self.place_authority(client);
            return false;
        }
        if self.connection.pending_session.is_some()
            || !link::seeded(client, self.link.org_unavailable)
            || self.phone_awaits_stage(client)
        {
            return false;
        }
        self.choose_home(client)
    }

    fn choose_home(&mut self, client: &Client) -> bool {
        let resuming = std::mem::take(&mut self.link.prefer_remembered);
        if (self.launch.session.is_none() || resuming)
            && self.quick.is_none()
            && self.restore_place(client, resuming)
        {
            return true;
        }
        let Some(topology) = &self.connection.topology else {
            return false;
        };
        if std::mem::take(&mut self.machines.makes_session) {
            let asked = self.launch.session.take();
            let free = asked.filter(|name| topology.session_named(name).is_none());
            let name = free.unwrap_or_else(|| self.fresh_session_name(None));
            self.create_session(name);
            return true;
        }
        if let Some(back) = self.returning_session(client, topology) {
            return back.key.map_or_else(
                || self.select_home_named(client, &back.name),
                |key| self.select_home_key(client, &key, None),
            );
        }
        // Asked for once: a killed session isn't made again. The quick
        // terminal's session is made again whenever it ends.
        let requested = match self.quick {
            Some(_) => Some(super::quick::SESSION.to_owned()),
            None => self.launch.session.take(),
        };
        let home = choose(
            requested.as_deref(),
            topology,
            inbox_name(client, topology).as_deref(),
        );
        match home {
            Home::Existing(name) => {
                self.select_home_named(client, &name);
            }
            Home::Missing(name) => self.ensure_session(name),
            Home::Nothing => return false,
        }
        true
    }

    fn returning_session<'a>(
        &self,
        client: &Client,
        topology: &'a Topology,
    ) -> Option<&'a SessionDescriptor> {
        let (name, key) = self.link.home.as_ref()?;
        if self.link.home_authority.is_some()
            && self.link.home_authority != self.place_authority(client)
        {
            return None;
        }
        returning(topology, name, *key)
    }
}

/// The Intake session's name: from the topology when it lists the Intake,
/// else from the organization replica's record.
fn inbox_name(client: &Client, topology: &Topology) -> Option<String> {
    let key = topology.inbox?;
    topology
        .session_keyed(&key)
        .map(|session| session.name.clone())
        .or_else(|| client.organization().session(&key).map(|s| s.name.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    use phux_protocol::wire::frame::SessionLifetime;
    fn session(id: u32, name: &str, created: i64) -> SessionDescriptor {
        SessionDescriptor {
            keep_empty: true,
            created_at_unix_secs: created,
            lifetime: Some(SessionLifetime::Persistent),
            members: 1,
            ..crate::test_support::server::bare_session(id, name)
        }
    }

    fn topology(sessions: Vec<SessionDescriptor>) -> Topology {
        crate::desk::topology(sessions, Vec::new())
    }

    #[test]
    fn the_home_session_is_chosen_by_name_inbox_then_recency() {
        // (label, sessions as (id, name, created), named, inbox, expected)
        type Case<'a> = (
            &'a str,
            &'a [(u32, &'a str, i64)],
            Option<&'a str>,
            Option<&'a str>,
            Home,
        );
        let existing = |name: &str| Home::Existing(name.into());
        let pair = [(1, "work", 10), (2, "inbox", 5)];
        let three = [(1, "old", 10), (2, "recent", 30), (3, "inbox", 20)];
        let quick = [(1, "work", 10), (2, "quick", 30)];
        let cases: &[Case<'_>] = &[
            (
                "an explicit name wins",
                &pair,
                Some("work"),
                Some("inbox"),
                existing("work"),
            ),
            (
                "an explicit name is never replaced",
                &pair,
                Some("new"),
                Some("inbox"),
                Home::Missing("new".into()),
            ),
            (
                "untargeted opens the inbox",
                &three,
                None,
                Some("inbox"),
                existing("inbox"),
            ),
            (
                "then the most recent",
                &three,
                None,
                None,
                existing("recent"),
            ),
            (
                "a blank name is untargeted",
                &three,
                Some("  "),
                None,
                existing("recent"),
            ),
            (
                "an unlisted inbox gives way",
                &pair[..1],
                None,
                Some("inbox"),
                existing("work"),
            ),
            (
                "never the quick session",
                &quick,
                None,
                None,
                existing("work"),
            ),
            (
                "quick asked for by name opens",
                &quick,
                Some("quick"),
                None,
                existing("quick"),
            ),
            (
                "nothing to open never invents a default",
                &[],
                None,
                None,
                Home::Nothing,
            ),
        ];
        for (label, sessions, named, inbox, expected) in cases {
            let graph = topology(
                sessions
                    .iter()
                    .map(|&(id, name, created)| session(id, name, created))
                    .collect(),
            );
            assert_eq!(choose(*named, &graph, *inbox), *expected, "{label}");
        }
    }

    #[test]
    fn the_main_window_lists_no_quick_session() {
        let graph = topology(vec![session(1, "work", 10), session(2, "quick", 30)]);
        let items = crate::palette::session_items(Some(&graph), &[]);
        let titles: Vec<_> = items.into_iter().map(|item| item.title).collect();
        assert_eq!(titles, ["work"], "the palette");
        let mut desk = crate::test_support::settings_window();
        desk.connection.topology = Some(graph);
        let names: Vec<_> = desk
            .ordered_sessions()
            .iter()
            .map(|s| s.name.clone())
            .collect();
        assert_eq!(names, ["work"], "the sidebar and session stepping");
    }

    #[test]
    fn a_reconnect_follows_the_key_and_never_a_reused_name() {
        let key = SessionKey::new([1; 16]).unwrap();
        let mut renamed = session(1, "renamed", 10);
        renamed.key = Some(key);
        let graph = topology(vec![renamed, session(2, "home", 20)]);
        assert_eq!(returning(&graph, "home", Some(key)).map(|s| s.id), Some(1));
        let other = SessionKey::new([2; 16]).unwrap();
        assert!(returning(&graph, "home", Some(other)).is_none());
        assert_eq!(returning(&graph, "home", None).map(|s| s.id), Some(2));
    }
}

#[cfg(test)]
mod reopen;
