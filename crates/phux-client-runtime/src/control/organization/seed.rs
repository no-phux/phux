//! Seeding the replica from paged `GET_ORGANIZATION` replies.

use super::{
    ArrangementKey, ArrangementOwner, ArrangementValue, Command, HandleMap, HashSet, ORG_PAGE_SIZE,
    OrgFilter, OrganizationPage, OrganizationReplica, ReplicaAction, ReplicaState, Seed,
};

impl OrganizationReplica {
    /// Forget everything: a different server, or one without
    /// `ORGANIZATION`.
    pub fn reset(&mut self) {
        let clock = std::mem::take(&mut self.topology_clock);
        *self = Self::default();
        self.topology_clock = clock;
    }

    /// Start a seed of `filter`: the replica buffers events until it ends.
    /// Returns the first page request.
    pub(crate) fn begin_seed(&mut self, filter: OrgFilter) -> Command {
        self.state = ReplicaState::Seeding;
        self.seed = Some(Seed { filter, page: None });
        Command::GetOrganization {
            filter,
            page_size: ORG_PAGE_SIZE,
            cursor: None,
        }
    }

    /// Whether a seed is in flight.
    #[must_use]
    pub const fn seeding(&self) -> bool {
        self.seed.is_some()
    }

    /// Feed one page of the seed. Returns the next page request, or, on the
    /// last page, installs the records and replays buffered events past the
    /// cut.
    pub(crate) fn apply_page(&mut self, mut page: OrganizationPage) -> ReplicaAction {
        let Some(seed) = self.seed.as_mut() else {
            return ReplicaAction::None;
        };
        let next = page.next_cursor.take();
        if let Some(first) = &mut seed.page {
            first.sessions.extend(page.sessions);
            first.resources.extend(page.resources);
        } else {
            seed.page = Some(page);
        }
        if let Some(cursor) = next {
            return ReplicaAction::NextPage(Command::GetOrganization {
                filter: seed.filter,
                page_size: ORG_PAGE_SIZE,
                cursor: Some(cursor),
            });
        }
        let Some(seed) = self.seed.take() else {
            return ReplicaAction::None;
        };
        let Some(first) = seed.page else {
            return ReplicaAction::None;
        };
        self.install(seed.filter, first);
        self.replay_buffered(seed.filter)
    }

    fn replay_buffered(&mut self, filter: OrgFilter) -> ReplicaAction {
        let buffered = std::mem::take(&mut self.buffered);
        let mut arrangements = HashSet::new();
        let mut refresh = None;
        for (seq, event) in buffered {
            // A reseed requested while replaying wins; the rest is moot.
            match self.apply_event(seq, &event) {
                ReplicaAction::Reseed => return ReplicaAction::Reseed,
                ReplicaAction::RefetchArrangement(key) => {
                    arrangements.insert(key);
                }
                ReplicaAction::RefetchSession(key) => {
                    // Only one seed can run. Widen the read only when replay
                    // needs records from more than one session.
                    let scope = OrgFilter::Session(key);
                    refresh = Some(match refresh {
                        Some(previous) if previous != scope => OrgFilter::All,
                        _ => scope,
                    });
                }
                _ => {}
            }
        }
        self.replay_refresh = refresh;
        ReplicaAction::Seeded {
            filter,
            arrangements,
        }
    }

    pub(in crate::control) const fn take_replay_refresh(&mut self) -> Option<OrgFilter> {
        self.replay_refresh.take()
    }

    /// The seed was refused or failed: drop it. The replica keeps what it
    /// had and reports itself stale.
    pub(crate) fn abandon_seed(&mut self) {
        self.seed = None;
        self.buffered.clear();
        self.state = ReplicaState::Stale;
    }

    fn install(&mut self, filter: OrgFilter, first: OrganizationPage) {
        if self
            .authority
            .is_some_and(|authority| authority != first.authority)
        {
            self.topology_snapshots.clear();
        }
        self.authority = Some(first.authority);
        if let OrgFilter::Session(key) = filter {
            let previous = self.session(&key).and_then(|session| session.arrangement);
            self.sessions.retain(|s| s.key != key);
            self.sessions.extend(first.sessions);
            self.forget_members(key);
            self.resources.extend(first.resources);
            self.retire_superseded_arrangement(previous);
        } else {
            self.intake = first.intake();
            self.snapshot_revision = first.snapshot_revision;
            self.journal_seq = first.journal_seq;
            self.sessions = first.sessions;
            self.resources = first.resources;
            self.handles = HandleMap::new();
            let known: HashSet<ArrangementKey> =
                self.sessions.iter().filter_map(|s| s.arrangement).collect();
            self.retain_arrangements(&known);
        }
        for resource in &self.resources {
            if let Some(live) = &resource.live {
                self.handles.insert(resource.key, live.clone());
            }
        }
        if self.state != ReplicaState::Stale || matches!(filter, OrgFilter::All) {
            self.state = ReplicaState::Live;
        }
    }

    /// Store an arrangement fetched with `ARRANGEMENT_GET`.
    pub(crate) fn apply_arrangement(&mut self, value: ArrangementValue) {
        if let ArrangementOwner::Session(owner) = value.owner {
            self.set_session_arrangement(owner, value.key);
        }
        self.cache_arrangement(value);
    }
}
