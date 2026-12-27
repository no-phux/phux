//! Retain on exit (ADR-0124): exit is a facet, close is a purge.
//!
//! A Terminal spawned with `retain_secs` (or under
//! `defaults.retain-on-exit`) stays in the registry as `Exited` when its
//! process exits: the wire id stays valid, the engine keeps its grid, and
//! `GET_STATE` reports an [`ExitFacet`]. It is purged through the ordinary
//! close path by expiry, the count bound (oldest evicted), a kill, or
//! shutdown, each of which cancels its engine token. The facet lives beside
//! the descriptor under the same id.

use std::collections::{HashMap, VecDeque};

use phux_core::ids::ResourceId;
use phux_protocol::wire::info::ExitFacet;

/// The operator's retention settings (`defaults.retain-on-exit*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RetainPolicy {
    /// Retain spawns that omit `retain_secs` (`defaults.retain-on-exit`).
    pub by_default: bool,
    /// What `retain_secs = 0` and a defaulted spawn get
    /// (`defaults.retain-on-exit-secs`).
    pub default_secs: u32,
    /// The cap on any requested retention (`defaults.retain-on-exit-max-secs`).
    pub max_secs: u32,
    /// How many exited resources may be retained at once; the oldest is
    /// purged first (`defaults.retain-on-exit-max`).
    pub max_count: u32,
}

impl Default for RetainPolicy {
    fn default() -> Self {
        Self {
            by_default: false,
            default_secs: phux_config::DEFAULT_RETAIN_ON_EXIT_SECS,
            max_secs: phux_config::DEFAULT_RETAIN_ON_EXIT_MAX_SECS,
            max_count: phux_config::DEFAULT_RETAIN_ON_EXIT_MAX,
        }
    }
}

/// Per-pane retention bookkeeping. Every entry is keyed by a registry id and
/// forgotten by the reap that retires it.
#[derive(Debug, Default)]
pub(crate) struct RetainedTable {
    /// Seconds each pane asked to be retained, resolved at spawn.
    requested: HashMap<ResourceId, u32>,
    /// The exit facet of every pane retained after its process exited.
    exited: HashMap<ResourceId, ExitFacet>,
    /// Retained panes not yet asked to leave, oldest first: the count
    /// bound's eviction order.
    order: VecDeque<ResourceId>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy() -> RetainPolicy {
        RetainPolicy {
            by_default: false,
            default_secs: 600,
            max_secs: 900,
            max_count: 2,
        }
    }

    #[test]
    fn an_absent_field_is_not_retained_unless_the_operator_says_so() {
        assert_eq!(policy().resolve(None), None);
        let by_default = RetainPolicy {
            by_default: true,
            ..policy()
        };
        assert_eq!(by_default.resolve(None), Some(600));
    }

    #[test]
    fn zero_is_the_default_and_every_value_is_capped() {
        assert_eq!(policy().resolve(Some(0)), Some(600));
        assert_eq!(policy().resolve(Some(30)), Some(30));
        assert_eq!(policy().resolve(Some(86_400)), Some(900));
    }

    #[test]
    fn retention_is_refused_while_a_close_is_pending_and_bounded_by_count() {
        let mut s = ServerState::new();
        s.config_mut().retain = policy();
        let mut panes = Vec::new();
        for name in ["a", "b", "c"] {
            let (_, pane) = s.seed_session(name);
            let token = CancellationToken::new();
            s.resources.register_token_for_test(pane, token);
            s.retained_mut().note_request(pane, 30);
            panes.push(pane);
        }
        s.mark_resource_closing(panes[0], CloseReason::Killed, CloseAttribution::default());
        assert!(
            s.retain_exited(panes[0], ExitOutcome::exited(0), 1)
                .is_none(),
            "a kill that raced the exit wins"
        );
        let first = s
            .retain_exited(panes[1], ExitOutcome::exited(3), 1)
            .expect("retained");
        let facet = s.retained().exit(panes[1]).expect("facet");
        assert_eq!(facet.exit_status, Some(3));
        assert_eq!(facet.retained_until_ms, 30_001);
        assert_eq!(first.hold, Duration::from_secs(30));
        assert!(!first.token.is_cancelled());
        let _ = s
            .retain_exited(panes[2], ExitOutcome::signaled(9), 2)
            .expect("retained");
        assert!(!first.token.is_cancelled(), "two fit under a bound of two");
        let (_, fourth) = s.seed_session("d");
        s.resources
            .register_token_for_test(fourth, CancellationToken::new());
        s.retained_mut().note_request(fourth, 30);
        let _ = s.retain_exited(fourth, ExitOutcome::exited(0), 3);
        assert!(first.token.is_cancelled(), "the oldest is evicted");
        assert_eq!(s.pending_close_reason(panes[1]), Some(CloseReason::Exited));
    }
}
