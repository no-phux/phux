//! Grants for tests: from the scopes that a test writes down.
//!
//! Compiled for this crate's own tests and, behind the `testing` feature, for
//! the benches.

use phux_protocol::scope::TerminalScopeSet;

use super::ConnectionGrant;
use super::engine::PolicyError;
use crate::auth::AuthenticatedCredential;

/// Parse a test's literal scopes.
///
/// # Panics
///
/// When a scope does not parse.
#[must_use]
#[allow(clippy::expect_used, reason = "a test's literal scopes must parse")]
pub(crate) fn parse_scopes(scopes: &[&str]) -> TerminalScopeSet {
    TerminalScopeSet::parse_all(scopes).expect("test scopes parse")
}

/// A scoped grant over `set`, as `credential`'s principal when there is one.
///
/// # Errors
///
/// [`PolicyError::Internal`] when `set` cannot back a grant.
pub(crate) fn scoped_grant(
    set: &TerminalScopeSet,
    credential: Option<&AuthenticatedCredential>,
) -> Result<ConnectionGrant, PolicyError> {
    ConnectionGrant::scoped(set.clone(), credential.map(|c| c.id.clone()))
        .map_err(|err| PolicyError::Internal(err.to_string()))
}
