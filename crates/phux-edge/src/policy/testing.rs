//! Grants for tests: from the scopes that a test writes down.
//!
//! Compiled for this crate's own tests and, behind the `testing` feature, for
//! the benches.

use phux_protocol::scope::TerminalScopeSet;

use super::ConnectionGrant;
use super::engine::PolicyError;
use crate::auth::AuthenticatedCredential;

pub use crate::test_support::parse_scopes;

/// A scoped grant over `set`, as `credential`'s principal when there is one.
///
/// # Errors
///
/// `PolicyError::Internal` when `set` cannot back a grant.
pub fn scoped_grant(
    set: &TerminalScopeSet,
    credential: Option<&AuthenticatedCredential>,
) -> Result<ConnectionGrant, PolicyError> {
    ConnectionGrant::scoped(set.clone(), credential.map(|c| c.id.clone()))
        .map_err(|err| PolicyError::Internal(err.to_string()))
}
