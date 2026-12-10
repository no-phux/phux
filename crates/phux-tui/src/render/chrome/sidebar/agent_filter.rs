//! Which agents the sidebar's Agents panel lists: a scope crossed with a
//! machine, picked from a chip row under its header or by `agents-filter`.
//!
//! [`filter_chips`] is the one layout the painter and hit test read.

use super::AgentEntry;

/// Which agents the panel admits, before the machine filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AgentScope {
    /// Every agent this client can see, on every session.
    #[default]
    All,
    /// The attached session's agents.
    Session,
    /// Only the agents that need a human (the attention ladder's top rungs).
    Attention,
}

impl AgentScope {
    /// Every scope, in chip and cycle order.
    pub(crate) const ALL: [Self; 3] = [Self::All, Self::Session, Self::Attention];

    /// The chip label: short enough that all three fit a 20-column strip.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Session => "this",
            Self::Attention => "need",
        }
    }

    /// The `agents-filter { scope }` argument naming this scope.
    #[must_use]
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Session => "session",
            Self::Attention => "attention",
        }
    }

    /// The scope an `agents-filter { scope }` argument names. Accepts the
    /// chip labels too, so what the strip shows is what a binding can say.
    /// `needs-you` is a long-standing alias for the attention scope.
    #[must_use]
    pub(crate) fn parse(value: &str) -> Option<Self> {
        if value == "needs-you" {
            return Some(Self::Attention);
        }
        Self::ALL
            .into_iter()
            .find(|scope| scope.name() == value || scope.label() == value)
    }

    /// The scope after this one, wrapping.
    #[must_use]
    pub(crate) const fn next(self) -> Self {
        match self {
            Self::All => Self::Session,
            Self::Session => Self::Attention,
            Self::Attention => Self::All,
        }
    }

    const fn admits(self, entry: &AgentEntry) -> bool {
        match self {
            Self::All => true,
            Self::Session => entry.session.is_none(),
            Self::Attention => entry.needs_human(),
        }
    }
}

/// Which machine's agents the panel admits.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum HostFilter {
    /// Every machine.
    #[default]
    Any,
    /// The machine this client is attached to (rows with no host).
    Here,
    /// One satellite host, by the name its rows carry.
    Host(String),
}

impl HostFilter {
    fn admits(&self, entry: &AgentEntry) -> bool {
        match self {
            Self::Any => true,
            Self::Here => entry.host.is_none(),
            Self::Host(name) => entry.host.as_deref() == Some(name.as_str()),
        }
    }

    /// The `@` chip's label.
    #[must_use]
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Any => "@all".to_owned(),
            Self::Here => "@here".to_owned(),
            Self::Host(name) => format!("@{name}"),
        }
    }

    /// The `agents-filter { host }` argument naming this filter.
    #[must_use]
    pub(crate) fn name(&self) -> &str {
        match self {
            Self::Any => "all",
            Self::Here => "here",
            Self::Host(name) => name,
        }
    }

    /// The filter an `agents-filter { host }` argument names: `all`, `here`,
    /// or a host name.
    #[must_use]
    pub(crate) fn parse(value: &str) -> Self {
        match value {
            "all" | "" => Self::Any,
            "here" | "local" => Self::Here,
            name => Self::Host(name.to_owned()),
        }
    }

    /// The machine after this one among `hosts` (the satellite names that
    /// have agents, in first-seen order): every machine, here, each
    /// satellite, then every machine again. A host that vanished restarts
    /// the cycle.
    #[must_use]
    pub(crate) fn next(&self, hosts: &[String]) -> Self {
        match self {
            Self::Any => Self::Here,
            Self::Here => hosts.first().cloned().map_or(Self::Any, Self::Host),
            Self::Host(name) => hosts
                .iter()
                .position(|host| host == name)
                .and_then(|at| hosts.get(at + 1))
                .cloned()
                .map_or(Self::Any, Self::Host),
        }
    }
}

/// The Agents panel's filter: a scope crossed with a machine.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct AgentFilter {
    /// Which agents.
    pub(crate) scope: AgentScope,
    /// Whose machine.
    pub(crate) host: HostFilter,
}

impl AgentFilter {
    /// Whether the panel lists `entry`.
    #[must_use]
    pub(crate) fn admits(&self, entry: &AgentEntry) -> bool {
        self.scope.admits(entry) && self.host.admits(entry)
    }
}

/// An `agents-filter` request: each half sets its part of the filter or
/// steps it, and an absent half leaves it alone. Bare `agents-filter` steps
/// the scope.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct FilterRequest {
    /// The scope to pick, or step.
    pub(crate) scope: Option<Step<AgentScope>>,
    /// The machine to pick, or step.
    pub(crate) host: Option<Step<HostFilter>>,
}

/// Pick a value, or move to the next one in its cycle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step<T> {
    /// Pick this value.
    Set(T),
    /// The value after the current one.
    Next,
}

impl FilterRequest {
    /// The filter this request makes of `current`, where `hosts` are the
    /// satellite machines that have agents ([`agent_hosts`]).
    #[must_use]
    pub(crate) fn apply(&self, current: &AgentFilter, hosts: &[String]) -> AgentFilter {
        let scope = match &self.scope {
            Some(Step::Set(scope)) => *scope,
            Some(Step::Next) => current.scope.next(),
            None if self.host.is_none() => current.scope.next(),
            None => current.scope,
        };
        let host = match &self.host {
            Some(Step::Set(host)) => host.clone(),
            Some(Step::Next) => current.host.next(hosts),
            None => current.host.clone(),
        };
        AgentFilter { scope, host }
    }
}

/// The satellite hosts among `agents`, in first-seen order: the machines
/// the `@` chip can step to besides every machine and here.
#[must_use]
pub(crate) fn agent_hosts(agents: &[AgentEntry]) -> Vec<String> {
    let mut hosts: Vec<String> = Vec::new();
    for host in agents.iter().filter_map(|entry| entry.host.as_ref()) {
        if !hosts.contains(host) {
            hosts.push(host.clone());
        }
    }
    hosts
}

/// One chip of the filter row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FilterChip {
    /// Picks this scope.
    Scope(AgentScope),
    /// Steps the machine filter.
    Host,
}

/// Narrowest text area the filter row needs: the three scope chips and the
/// single spaces between them.
pub(crate) const MIN_FILTER_COLS: u16 = 13;

/// Narrowest text area that pads every scope chip by a cell each side, so
/// the active one reads as a pill rather than a highlighted word.
pub(crate) const PILL_FILTER_COLS: u16 = 17;

/// The cells each side of a chip's label.
///
/// One when the row fits pills ([`PILL_FILTER_COLS`]) and, when the agents
/// span machines, a padded `@` chip after them; else none, so padding never
/// costs the `@`.
#[must_use]
pub(crate) const fn chip_pad(text_w: u16, host_chip: bool) -> u16 {
    let need = PILL_FILTER_COLS + if host_chip { 4 } else { 0 };
    if text_w >= need { 1 } else { 0 }
}

/// The filter row's chips as `(start, width, chip)`.
///
/// Scope chips sit at fixed offsets, then the `@` chip; each chip's padded
/// label is its click target. Padded chips abut, their padding the gap;
/// unpadded ones keep a single space between them. Empty below
/// [`MIN_FILTER_COLS`].
#[must_use]
pub(crate) fn filter_chips(text_w: u16, host_chip: bool) -> Vec<(u16, u16, FilterChip)> {
    if text_w < MIN_FILTER_COLS {
        return Vec::new();
    }
    let pad = chip_pad(text_w, host_chip);
    let gap = 1 - pad;
    let mut chips = Vec::with_capacity(4);
    let mut x = 0u16;
    for scope in AgentScope::ALL {
        let w = u16::try_from(scope.label().len()).unwrap_or(u16::MAX) + 2 * pad;
        chips.push((x, w, FilterChip::Scope(scope)));
        x = x.saturating_add(w + gap);
    }
    // The `@` chip needs room for `@` and at least two more cells.
    if host_chip && text_w >= x + 3 {
        chips.push((x, text_w - x, FilterChip::Host));
    }
    chips
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_client::agent_meta::AgentMetaState;

    fn entry(session: Option<&str>, host: Option<&str>, state: AgentMetaState) -> AgentEntry {
        AgentEntry {
            session: session.map(str::to_owned),
            session_id: None,
            resource: None,
            window: 0,
            window_name: "w".to_owned(),
            pane: None,
            name: "claude".to_owned(),
            state,
            attention: false,
            host: host.map(str::to_owned),
            seen: false,
            unseen: None,
        }
    }

    /// Scope and machine compose: `this` keeps our session's rows, `need`
    /// keeps the attention rungs, and a host filter keeps that machine's.
    #[test]
    fn scope_and_host_compose() {
        let ours = entry(None, None, AgentMetaState::Working);
        let peer_blocked = entry(Some("api"), None, AgentMetaState::Blocked);
        let satellite = entry(Some("edge"), Some("edge"), AgentMetaState::Working);
        let filter = |scope, host| AgentFilter { scope, host };
        let all = filter(AgentScope::All, HostFilter::Any);
        assert!(all.admits(&ours) && all.admits(&peer_blocked) && all.admits(&satellite));
        let this = filter(AgentScope::Session, HostFilter::Any);
        assert!(this.admits(&ours) && !this.admits(&peer_blocked));
        let need = filter(AgentScope::Attention, HostFilter::Any);
        assert!(!need.admits(&ours) && need.admits(&peer_blocked));
        let here = filter(AgentScope::All, HostFilter::Here);
        assert!(here.admits(&ours) && !here.admits(&satellite));
        let edge = filter(AgentScope::All, HostFilter::Host("edge".to_owned()));
        assert!(edge.admits(&satellite) && !edge.admits(&ours));
    }

    /// The `@` chip steps every machine, here, each satellite, and wraps.
    #[test]
    fn host_filter_cycles_through_the_machines_with_agents() {
        let hosts = vec!["edge".to_owned(), "gpu".to_owned()];
        let mut filter = HostFilter::Any;
        let mut seen = Vec::new();
        for _ in 0..5 {
            filter = filter.next(&hosts);
            seen.push(filter.label());
        }
        assert_eq!(seen, ["@here", "@edge", "@gpu", "@all", "@here"]);
        assert_eq!(
            HostFilter::Host("gone".to_owned()).next(&hosts),
            HostFilter::Any
        );
    }

    /// The scope chips sit at fixed offsets; the `@` chip takes the rest of
    /// a row wide enough for it; a narrow row has no chips at all.
    #[test]
    fn chips_lay_out_at_fixed_offsets() {
        assert_eq!(
            filter_chips(17, true),
            vec![
                (0, 3, FilterChip::Scope(AgentScope::All)),
                (4, 4, FilterChip::Scope(AgentScope::Session)),
                (9, 4, FilterChip::Scope(AgentScope::Attention)),
                (14, 3, FilterChip::Host),
            ]
        );
        assert_eq!(filter_chips(16, false).len(), 3);
        assert!(filter_chips(MIN_FILTER_COLS - 1, true).is_empty());
    }

    /// From [`PILL_FILTER_COLS`] each scope chip is padded a cell each side
    /// and the chips abut, so the active one is a pill and every target is
    /// wider. Padding never pushes out the `@` chip.
    #[test]
    fn a_wide_row_pads_the_chips_into_pills() {
        assert_eq!(
            filter_chips(PILL_FILTER_COLS, false),
            vec![
                (0, 5, FilterChip::Scope(AgentScope::All)),
                (5, 6, FilterChip::Scope(AgentScope::Session)),
                (11, 6, FilterChip::Scope(AgentScope::Attention)),
            ]
        );
        assert_eq!(
            filter_chips(22, true),
            vec![
                (0, 5, FilterChip::Scope(AgentScope::All)),
                (5, 6, FilterChip::Scope(AgentScope::Session)),
                (11, 6, FilterChip::Scope(AgentScope::Attention)),
                (17, 5, FilterChip::Host),
            ]
        );
        let tight = filter_chips(PILL_FILTER_COLS, true);
        assert_eq!(tight.last(), Some(&(14, 3, FilterChip::Host)), "{tight:?}");
    }

    /// A bare request steps the scope; each half otherwise sets or steps only
    /// its own part.
    #[test]
    fn requests_set_or_step_their_half() {
        let hosts = vec!["edge".to_owned()];
        let start = AgentFilter::default();
        let bare = FilterRequest::default().apply(&start, &hosts);
        assert_eq!(bare.scope, AgentScope::Session);
        assert_eq!(bare.host, HostFilter::Any);
        let host_only = FilterRequest {
            scope: None,
            host: Some(Step::Next),
        }
        .apply(&start, &hosts);
        assert_eq!(host_only.scope, AgentScope::All);
        assert_eq!(host_only.host, HostFilter::Here);
        let pick = FilterRequest {
            scope: Some(Step::Set(AgentScope::Attention)),
            host: Some(Step::Set(HostFilter::Host("edge".to_owned()))),
        }
        .apply(&start, &hosts);
        assert_eq!(pick.scope, AgentScope::Attention);
        assert_eq!(pick.host, HostFilter::Host("edge".to_owned()));
    }

    /// Bindings may name a scope by its argument or its chip label.
    #[test]
    fn scopes_round_trip_through_their_names() {
        for scope in AgentScope::ALL {
            assert_eq!(AgentScope::parse(scope.name()), Some(scope));
            assert_eq!(AgentScope::parse(scope.label()), Some(scope));
        }
        assert_eq!(AgentScope::parse("needs-you"), Some(AgentScope::Attention));
        assert_eq!(AgentScope::parse("bogus"), None);
    }
}
