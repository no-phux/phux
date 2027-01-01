//! Read-only share links.
//!
//! A share link is a pairing-store credential: a SHA-256 verifier in the
//! owner-only `remote-tokens` file, compared in constant time, listed by
//! `phux pair ls` and ended by `phux pair revoke`. What sets it apart is its
//! principal, [`SHARE_LINK_PRINCIPAL`], and one scope naming one session or
//! one block, of any kind, by its persistent key. Only the WebSocket listener admits one, and without a
//! client certificate; the `paired` engine then mints the view-only grant
//! [`share_link_ceiling`] allows and nothing else.

use std::path::Path;

use jiff::Timestamp;
use phux_protocol::ids::{ResourceKey, SessionKey};
use phux_protocol::kinds::{Verb, Verbs};
use phux_protocol::scope::{ScopeGrant, Selector, TerminalScopeSet};

use super::{AuthError, AuthenticatedCredential, MintedCredential, mint_credential};

/// The principal every share link is minted with.
pub(crate) const SHARE_LINK_PRINCIPAL: &str = "share-link";

/// What a link shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkTo {
    /// One session and all that is in it.
    Session(SessionKey),
    /// One block, of whatever kind, and nothing beside it.
    Block(ResourceKey),
}

impl LinkTo {
    /// The one thing a stored scope names. A server older than links to blocks
    /// refuses the scope of one, for it knows only `session:`.
    const fn of(selector: &Selector) -> Option<Self> {
        match selector {
            Selector::Session(key) => Some(Self::Session(*key)),
            Selector::Resource(key) => Some(Self::Block(*key)),
            _ => None,
        }
    }

    /// It, as a scope names it: `session:KEY` or `resource:KEY`.
    #[must_use]
    pub fn scope(self) -> String {
        self.selector().to_string()
    }

    const fn selector(self) -> Selector {
        match self {
            Self::Session(key) => Selector::Session(key),
            Self::Block(key) => Selector::Resource(key),
        }
    }

    const fn grant(self) -> ScopeGrant {
        ScopeGrant::new(SHARE_LINK_VERBS, self.selector())
    }
}

/// What a share link may do on what it shows: list it and read it. Never
/// `bind`, `input`, `create`, `signal` or anything on another selector.
const SHARE_LINK_VERBS: Verbs = Verbs::of(&[Verb::Inventory, Verb::Observe]);

/// Mint a share link that shows `to` and stops admitting at
/// `expires_at`. The bearer is returned once and stored only as a verifier.
///
/// # Errors
///
/// As for any minted credential: the store could not be read, locked or written.
pub fn mint_share_link(
    path: &Path,
    to: LinkTo,
    expires_at: Timestamp,
) -> Result<MintedCredential, AuthError> {
    let scope = to.grant().to_string();
    mint_credential(path, Some(SHARE_LINK_PRINCIPAL), &[scope], Some(expires_at))
}

/// End every link to a block that is gone. Whether there was one.
///
/// # Errors
///
/// The store could not be read, locked or written.
pub fn end_links_to(path: &Path, block: ResourceKey) -> Result<bool, AuthError> {
    let scope = LinkTo::Block(block).grant().to_string();
    let is_to_it = |record: &super::CredentialRecord| {
        record.principal == SHARE_LINK_PRINCIPAL
            && record.revoked_at.is_none()
            && record.scopes == [scope.as_str()]
    };
    if !path.exists() {
        return Ok(false);
    }
    Ok(super::lifecycle::revoke_where(path, is_to_it)?.is_some())
}

/// A link that somebody came with.
#[derive(Debug, Clone, Copy)]
pub struct Link {
    /// What it shows.
    pub to: LinkTo,
    /// When it was made. What came to be later under the same key is something
    /// else, which it does not show.
    pub made: Timestamp,
}

impl Link {
    /// `None` for every other credential, and for a link that names nothing.
    #[must_use]
    pub fn of(credential: &AuthenticatedCredential) -> Option<Self> {
        let [scope] = credential.scopes.as_slice() else {
            return None;
        };
        let to = LinkTo::of(&ScopeGrant::parse(scope).ok()?.selector)?;
        is_share_link(credential).then_some(Self {
            to,
            made: credential.issued_at,
        })
    }
}

/// Whether `credential` is a share link.
#[must_use]
pub(crate) fn is_share_link(credential: &AuthenticatedCredential) -> bool {
    credential.principal == SHARE_LINK_PRINCIPAL
}

/// The ceiling a share link's connection holds: [`SHARE_LINK_VERBS`] on the
/// one session or block its scope names, rebuilt from the key alone so a
/// widened record still grants no more. `None` (refuse) for anything but
/// exactly one `session:` or `resource:` scope on a credential that expires.
#[must_use]
pub(crate) fn share_link_ceiling(credential: &AuthenticatedCredential) -> Option<TerminalScopeSet> {
    credential.expires_at?;
    let [scope] = credential.scopes.as_slice() else {
        return None;
    };
    let to = LinkTo::of(&ScopeGrant::parse(scope).ok()?.selector)?;
    TerminalScopeSet::from_grants([to.grant()]).ok()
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
        let minted = mint_share_link(path, LinkTo::Session(key), Timestamp::now() + ttl)?;
        Ok((minted.id.clone(), hex::decode(minted.secret())?))
    }

    /// Whatever a stored record says, a link reads one session or one block.
    #[test]
    fn a_link_is_never_wider_than_one_thing_to_look_at() -> Outcome {
        let session = SessionKey::new([7; 16]).ok_or("a nonzero key")?;
        let block = ResourceKey::new([8; 16]).ok_or("a nonzero key")?;
        for to in [LinkTo::Session(session), LinkTo::Block(block)] {
            let selector = to.grant().selector;
            let wide = format!("*@{selector}");
            let ceiling = share_link_ceiling(&link(&[&wide], true));
            assert!(
                matches!(ceiling.as_ref().map(TerminalScopeSet::grants), Some([grant])
                    if grant.verbs == SHARE_LINK_VERBS && grant.selector == selector),
                "{ceiling:?}"
            );
            assert!(share_link_ceiling(&link(&[&wide], false)).is_none());
            assert!(share_link_ceiling(&link(&[&wide, &wide], true)).is_none());
        }
        let both = [session.to_string(), block.to_string()];
        let both = [
            format!("observe@session:{}", both[0]),
            format!("observe@resource:{}", both[1]),
        ];
        assert!(share_link_ceiling(&link(&[&both[0], &both[1]], true)).is_none());
        for other in [
            "global",
            "host",
            "terminal:1",
            "group:1",
            "page",
            "window",
            "display",
        ] {
            let scope = format!("observe@{other}");
            assert!(
                share_link_ceiling(&link(&[&scope], true)).is_none(),
                "{scope}"
            );
        }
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
        let admitted = store.authenticate_browser(&secret);
        assert!(admitted.as_ref().is_some_and(is_share_link), "{admitted:?}");
        super::super::revoke_credential(&path, &id)?;
        assert!(store.authenticate_browser(&secret).is_none());
        Ok(())
    }

    #[test]
    fn links_to_a_block_end_with_it() -> Outcome {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("remote-tokens");
        let block = ResourceKey::new([8; 16]).ok_or("a nonzero key")?;
        let other = ResourceKey::new([9; 16]).ok_or("a nonzero key")?;
        assert!(!end_links_to(&path, block)?);
        let ends = Timestamp::now() + jiff::SignedDuration::from_hours(1);
        let mut secrets = Vec::new();
        for to in [block, block, other] {
            let made = mint_share_link(&path, LinkTo::Block(to), ends)?;
            secrets.push(hex::decode(made.secret())?);
        }
        assert!(end_links_to(&path, block)?);
        assert!(!end_links_to(&path, block)?);
        let store = super::super::ReloadingTokenStore::load(path)?;
        let opens = secrets
            .iter()
            .map(|secret| store.authenticate_browser(secret));
        let opens: Vec<_> = opens.map(|came| came.is_some()).collect();
        assert_eq!(opens, [false, false, true]);
        Ok(())
    }

    #[test]
    fn an_expired_link_is_refused() -> Outcome {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("remote-tokens");
        let (_, secret) = mint(&path, jiff::SignedDuration::ZERO)?;
        let store = super::super::ReloadingTokenStore::load(path)?;
        assert!(store.authenticate_browser(&secret).is_none());
        Ok(())
    }
}
