//! Advisory path leases. The address identifies the coordination principal;
//! the fence identifies one acquisition, including all its paths. Neither a
//! label nor a process-liveness observation authorizes another incarnation.

use serde::{Deserialize, Serialize};

/// Longest lease lifetime. Expiry, not process death, frees forgotten claims.
pub const MAX_CLAIM_SECS: u64 = 24 * 60 * 60;

/// Acquire a new lease. This never implicitly renews an existing acquisition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TakeClaim {
    /// Coordination address, not a secret or an authentication credential.
    pub holder: String,
    /// Absolute paths, acquired atomically under one fence.
    pub paths: Vec<String>,
    /// Exclude every other acquisition, including this address's other leases.
    pub exclusive: bool,
    /// Lifetime, from 1 second through [`MAX_CLAIM_SECS`].
    pub ttl_secs: u64,
    /// Reason shown to other agents.
    pub note: String,
}

/// One path in a live lease.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Claim {
    /// The path and everything beneath it.
    pub path: String,
    /// Address as written; labels are display, not different owners.
    pub holder: String,
    /// Whether overlapping acquisitions are excluded.
    pub exclusive: bool,
    /// The incarnation shared by every path acquired together.
    pub fence: u64,
    /// Why the path is held.
    pub note: String,
    /// Authoritative expiry, in Unix seconds.
    pub expires_at: u64,
}

/// Acquisition either grants every path or changes nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "outcome", content = "claims", rename_all = "snake_case")]
pub enum ClaimOutcome {
    /// All paths, sharing one new fence.
    Granted(Vec<Claim>),
    /// The live acquisitions that prevented the request.
    Conflict(Vec<Claim>),
}

/// Extend exactly one live acquisition without changing its paths or mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenewClaim {
    /// Address that acquired the lease.
    pub holder: String,
    /// Fence returned by that acquisition, not a newly discovered replacement.
    pub fence: u64,
    /// Lifetime from the current time, within [`MAX_CLAIM_SECS`].
    pub ttl_secs: u64,
}

/// Release exactly one acquisition. Repeating its cleanup is harmless.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseClaim {
    /// Address that acquired the lease.
    pub holder: String,
    /// Fence returned by that acquisition. No name-only or release-all mutation.
    pub fence: u64,
}

/// Read-only selection of live claims.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimFilter {
    /// Include paths overlapping this absolute path.
    pub path: Option<String>,
    /// Include this canonical address, regardless of display label.
    pub holder: Option<String>,
}
