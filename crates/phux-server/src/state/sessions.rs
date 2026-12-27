use phux_core::ids::{ResourceId, SessionId};
use phux_core::registry::Registry;

use super::{ServerState, SessionTable};

impl ServerState {
    /// The organization registry and per-session ledgers, read-only: session
    /// changes commit and journal through `ServerState`.
    #[must_use]
    pub(crate) const fn sessions(&self) -> &SessionTable {
        &self.sessions
    }

    /// The organization registry: every session and resource record with
    /// its live handle.
    #[must_use]
    pub const fn registry(&self) -> &Registry {
        &self.sessions.registry
    }

    /// Change records without a request, as only a test does.
    #[cfg(test)]
    pub(crate) fn rewrite_records(&mut self, transition: &phux_core::Transition) {
        self.sessions.rewrite(transition);
    }

    /// Live or activating session members, in membership order, of every kind.
    #[must_use]
    pub(crate) fn session_resources(&self, session: SessionId) -> Vec<ResourceId> {
        self.registry()
            .members(session)
            .into_iter()
            .filter(|id| self.resource_is_visible(*id))
            .collect()
    }

    /// The session a request with no session and no touch history lands
    /// on: the oldest session with a live pane, else the oldest one other
    /// than the Intake. Empty Intake is never picked: older clients know
    /// nothing of it.
    #[must_use]
    pub(crate) fn fallback_session(&self) -> Option<SessionId> {
        let intake = self.org().authority().intake_session();
        let mut sessions: Vec<(phux_core::Stamp, SessionId, bool)> = self
            .sessions
            .registry
            .sessions()
            .map(|(id, s)| (s.created, id, s.key == intake))
            .collect();
        sessions.sort_by_key(|(created, _, is_intake)| (*is_intake, *created));
        sessions
            .iter()
            .find(|(_, id, _)| !self.session_resources(*id).is_empty())
            .or_else(|| sessions.iter().find(|(_, _, is_intake)| !is_intake))
            .map(|(_, id, _)| *id)
    }

    /// Commit an empty persistent session named `name` (the owner's
    /// `--empty`). `None` when the name is taken or the write is refused.
    #[cfg(test)]
    pub(crate) fn seed_empty_session(&mut self, name: &str) -> Option<SessionId> {
        self.create_empty_session(name, SessionLifetime::Persistent, &Actor::owner())
            .ok()
    }

    /// Commit a Terminal record in `session` whose actor the caller starts.
    /// `None` if `session` is unknown or the write is refused.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn add_pane_to_session(&mut self, session: SessionId) -> Option<ResourceId> {
        self.create_terminal(
            TerminalTarget::Session(session),
            TerminalLaunch::default(),
            ExitPolicy::Remove,
            &Actor::owner(),
        )
        .ok()
        .map(|(_, id)| id)
    }

    /// Commit an agent conversation bound to `parent` as the owner (tests
    /// and in-process tools). `None` when refused.
    #[cfg(test)]
    pub(crate) fn new_agent_session(
        &mut self,
        parent: ResourceId,
        facet: &phux_core::resource::AgentFacet,
    ) -> Option<ResourceId> {
        let launch = phux_core::LaunchSpec::Agent(phux_core::resource::AgentLaunch {
            provider: facet.provider.clone(),
            native_id: facet.native_id.clone(),
        });
        let id = self
            .create_child(
                parent,
                phux_core::NewResource::child(launch, None),
                &Actor::owner(),
            )
            .ok()?;
        if let Some(agent) = self
            .registry_mut()
            .resource_mut(id)
            .and_then(|d| d.agent.as_mut())
        {
            agent.state.clone_from(&facet.state);
        }
        Some(id)
    }
}
