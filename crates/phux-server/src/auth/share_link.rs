//! Read-only share links (`docs/remote.md#sharing-a-session-read-only`).
//!
//! A share link is a pairing-store credential: a SHA-256 verifier in the
//! owner-only `remote-tokens` file, compared in constant time, listed by
//! `phux pair ls` and ended by `phux pair revoke`. What sets it apart is its
//! principal, [`SHARE_LINK_PRINCIPAL`], and one scope naming one session by
//! its persistent key. Only the WebSocket listener admits one, and without a
//! client certificate; the `paired` engine then mints the view-only grant
//! [`share_link_ceiling`] allows and nothing else.

use std::path::Path;

use jiff::Timestamp;
use phux_protocol::ids::SessionKey;
use phux_protocol::kinds::{Verb, Verbs};
use phux_protocol::scope::{ScopeGrant, Selector, TerminalScopeSet};

use super::{AuthError, AuthenticatedCredential, MintedCredential, mint_credential};

/// The principal every share link is minted with.
pub const SHARE_LINK_PRINCIPAL: &str = "share-link";

/// What a share link may do on its session: list it and read it. Never
/// `bind`, `input`, `create`, `signal` or anything on another selector.
const SHARE_LINK_VERBS: Verbs = Verbs::of(&[Verb::Inventory, Verb::Observe]);

/// Mint a share link for the session `key` that stops admitting at
/// `expires_at`. The bearer is returned once and stored only as a verifier.
///
/// # Errors
///
/// As [`mint_credential`]: the store could not be read, locked or written.
pub fn mint_share_link(
    path: &Path,
    key: &SessionKey,
    expires_at: Timestamp,
) -> Result<MintedCredential, AuthError> {
    let scope = ScopeGrant::new(SHARE_LINK_VERBS, Selector::Session(*key)).to_string();
    mint_credential(path, Some(SHARE_LINK_PRINCIPAL), &[scope], Some(expires_at))
}

/// Whether `credential` is a share link.
#[must_use]
pub(crate) fn is_share_link(credential: &AuthenticatedCredential) -> bool {
    credential.principal == SHARE_LINK_PRINCIPAL
}

/// The ceiling a share link's connection holds: [`SHARE_LINK_VERBS`] on the
/// one session its scope names, rebuilt from the key alone so a widened
/// record still grants no more. `None` (refuse) for anything but exactly
/// one `session:` scope on a credential that expires.
#[must_use]
pub(crate) fn share_link_ceiling(credential: &AuthenticatedCredential) -> Option<TerminalScopeSet> {
    credential.expires_at?;
    let [scope] = credential.scopes.as_slice() else {
        return None;
    };
    let Selector::Session(key) = ScopeGrant::parse(scope).ok()?.selector else {
        return None;
    };
    TerminalScopeSet::from_grants([ScopeGrant::new(SHARE_LINK_VERBS, Selector::Session(key))]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    type Outcome = Result<(), Box<dyn std::error::Error>>;

    fn link(scopes: &[&str], expires: bool) -> AuthenticatedCredential {
        AuthenticatedCredential {
            principal: SHARE_LINK_PRINCIPAL.to_owned(),
            expires_at: expires.then(|| Timestamp::now() + jiff::SignedDuration::from_hours(1)),
            ..crate::test_support::credential("share", scopes)
        }
    }

    fn mint(
        path: &Path,
        ttl: jiff::SignedDuration,
    ) -> Result<(String, Vec<u8>), Box<dyn std::error::Error>> {
        let key = SessionKey::new([7; 16]).ok_or("a nonzero key")?;
        let minted = mint_share_link(path, &key, Timestamp::now() + ttl)?;
        Ok((minted.id.clone(), hex::decode(minted.secret())?))
    }

    #[test]
    fn only_one_expiring_session_scope_mints_a_ceiling_and_never_more_than_read() -> Outcome {
        let key = SessionKey::new([7; 16]).ok_or("a nonzero key")?;
        let wide = format!("*@session:{key}");
        let ceiling = share_link_ceiling(&link(&[&wide], true));
        assert!(
            matches!(ceiling.as_ref().map(TerminalScopeSet::grants), Some([grant])
                if grant.verbs == SHARE_LINK_VERBS && matches!(grant.selector, Selector::Session(_))),
            "{ceiling:?}"
        );
        assert!(share_link_ceiling(&link(&[&wide], false)).is_none());
        assert!(share_link_ceiling(&link(&["observe@global"], true)).is_none());
        assert!(share_link_ceiling(&link(&[&wide, &wide], true)).is_none());
        assert!(share_link_ceiling(&link(&[], true)).is_none());
        Ok(())
    }

    #[test]
    fn a_link_admits_only_on_the_browser_path_until_revoked() -> Outcome {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("remote-tokens");
        let (id, secret) = mint(&path, jiff::SignedDuration::from_hours(1))?;
        let store = super::super::ReloadingTokenStore::load(path.clone())?;
        assert!(
            store.authenticate_and_touch(&secret).is_none(),
            "QUIC and relays refuse it"
        );
        let admitted = store.authenticate_browser_and_touch(&secret);
        assert!(admitted.as_ref().is_some_and(is_share_link), "{admitted:?}");
        super::super::revoke_credential(&path, &id)?;
        assert!(store.authenticate_browser_and_touch(&secret).is_none());
        Ok(())
    }

    #[test]
    fn an_expired_link_is_refused() -> Outcome {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("remote-tokens");
        let (_, secret) = mint(&path, jiff::SignedDuration::ZERO)?;
        let store = super::super::ReloadingTokenStore::load(path)?;
        assert!(store.authenticate_browser_and_touch(&secret).is_none());
        Ok(())
    }
}
