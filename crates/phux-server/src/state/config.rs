//! Boot-time configuration owned by [`super::ServerState`]: built once from
//! [`crate::runtime::ServerConfig`] and the resolved policy posture before the
//! state exists. After that only a reload changes it, through
//! [`StateConfig::take_defaults`] (tests use `config_mut`).

use std::time::Duration;

/// Approval bounds handed to the approval table at construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApprovalLimits {
    /// How long a held action waits before it expires.
    pub ttl: Duration,
    /// Held actions one connection may have pending.
    pub max_pending: u32,
    /// Held actions the whole server may have pending.
    pub max_total: u32,
}

impl Default for ApprovalLimits {
    fn default() -> Self {
        Self {
            ttl: Duration::from_secs(u64::from(phux_config::DEFAULT_APPROVAL_TTL_SECS)),
            max_pending: phux_config::DEFAULT_APPROVAL_MAX_PENDING,
            max_total: phux_config::DEFAULT_APPROVAL_MAX_PENDING_TOTAL,
        }
    }
}

impl ApprovalLimits {
    /// As the person's config has them.
    #[must_use]
    pub fn of(defaults: &phux_config::DefaultsCfg) -> Self {
        Self {
            ttl: Duration::from_secs(u64::from(defaults.approval_ttl_secs)),
            max_pending: defaults.approval_max_pending,
            max_total: defaults.approval_max_pending_total,
        }
    }
}
