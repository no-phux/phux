//! A guest who comes in a browser: a ticket that works once, and the secret of
//! the tab that used it (`docs/security.md#guests-in-a-browser`).
//!
//! Both are generations of one credential in the pairing store, so that the
//! store's rules hold for them: only hashes are kept, they are compared in
//! constant time, and an end counts for open connections too. Neither says
//! what the guest may do. That is in the list of guests, which every dial reads
//! ([`crate::workload::tickets::tab_of`]).

use std::collections::BTreeMap;
use std::path::Path;

use jiff::Timestamp;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use super::lifecycle::{commit, load_file_for_update};
use super::{
    AuthError, AuthenticatedCredential, CredentialFile, CredentialRecord, MintedCredential,
    TokenStore, decode_verifier, random_identity_and_secret, verifier,
};
use crate::secure_file::with_lock;

/// Who has a ticket. It lets nobody in by itself.
const TICKET: &str = "guest-ticket";

/// Who has the secret of a tab.
const TAB: &str = "guest-tab";

/// Whether `credential` is the secret of a guest's tab.
pub(crate) fn is_guest_tab(credential: &AuthenticatedCredential) -> bool {
    credential.principal == TAB
}

/// How far a guest in a browser is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TabState {
    /// The ticket can still be used.
    Waits,
    /// A tab has used it, and can come in.
    In,
    /// It is too old.
    Expired,
    /// It was taken back.
    Revoked,
}

impl CredentialRecord {
    /// A ticket is only ever traded, so it is no secret to come in with.
    pub(super) fn is_guest_ticket(&self) -> bool {
        self.principal == TICKET
    }

    /// Whether this is a ticket or what it was traded for.
    pub(super) fn is_browser_guest(&self) -> bool {
        self.is_guest_ticket() || self.principal == TAB
    }

    pub(super) fn is_live_at(&self, now: Timestamp) -> bool {
        self.revoked_at.is_none()
            && self.expires_at.is_none_or(|expiry| now < expiry)
            && self.first_use_by.is_none_or(|deadline| now < deadline)
            && self.issued_at <= now
    }

    fn is_of(&self, secret: &[u8]) -> bool {
        let hash = Sha256::digest(secret);
        decode_verifier(&self.verifier).is_ok_and(|verifier| verifier.ct_eq(&hash).into())
    }
}

/// Mint a ticket that has to be used by `first_use_by`. What it is traded for
/// ends at `ends`.
///
/// # Errors
///
/// The store could not be read, locked or written.
pub(crate) fn mint_guest_ticket(
    path: &Path,
    first_use_by: Timestamp,
    ends: Timestamp,
) -> Result<MintedCredential, AuthError> {
    with_lock(path, |held| {
        let mut file = load_file_for_update(path)?;
        let (id, secret) = random_identity_and_secret()?;
        file.credentials.push(CredentialRecord {
            id: id.clone(),
            verifier: verifier(&secret),
            principal: TICKET.to_owned(),
            scopes: Vec::new(),
            issued_at: Timestamp::now(),
            expires_at: Some(ends),
            revoked_at: None,
            generation: 1,
            last_seen: None,
            first_use_by: Some(first_use_by),
        });
        let outcome = commit(path, &file, held)?;
        Ok(MintedCredential {
            id,
            generation: 1,
            secret: hex::encode(secret),
            durable: outcome.is_durable(),
        })
    })
}

/// Forget a ticket that nobody was given.
///
/// # Errors
///
/// The store could not be read, locked or written.
pub(crate) fn forget_guest_ticket(path: &Path, id: &str) -> Result<(), AuthError> {
    with_lock(path, |held| {
        let mut file = load_file_for_update(path)?;
        file.credentials
            .retain(|one| one.id != id || !one.is_guest_ticket());
        commit(path, &file, held).map(drop)
    })
}

/// Use up `ticket` for a tab that has `secret` from then on.
///
/// The same two are let in again, since the answer may have been lost. The
/// ticket with another secret is refused, and so is one that is its own secret:
/// that was in an address.
///
/// # Errors
///
/// The store could not be read, locked or written.
pub(super) fn trade_guest_ticket(
    path: &Path,
    ticket: &[u8],
    secret: &[u8],
) -> Result<Option<AuthenticatedCredential>, AuthError> {
    if bool::from(ticket.ct_eq(secret)) {
        return Ok(None);
    }
    with_lock(path, |held| {
        let mut file = load_file_for_update(path)?;
        let now = Timestamp::now();
        let Some(id) = file.ticket(ticket).map(|record| record.id.clone()) else {
            return Ok(None);
        };
        if file.use_up(&id, secret, now) {
            commit(path, &file, held)?;
        }
        let came = TokenStore { file }.authenticate_at(secret, now);
        Ok(came.filter(|came| came.id == id && is_guest_tab(came)))
    })
}

impl CredentialFile {
    /// Every record is compared, whichever it is.
    fn ticket(&self, ticket: &[u8]) -> Option<&CredentialRecord> {
        let tickets = self.credentials.iter().filter(|one| one.is_guest_ticket());
        tickets.fold(None, |found, one| {
            one.is_of(ticket).then_some(one).or(found)
        })
    }

    /// Make the ticket `id` the tab that has `secret`. `false` when it is over,
    /// or was used before.
    fn use_up(&mut self, id: &str, secret: &[u8], now: Timestamp) -> bool {
        let mut all = self.credentials.iter_mut();
        let ticket = all.find(|one| one.id == id && one.is_guest_ticket() && one.is_live_at(now));
        let Some(ticket) = ticket else {
            return false;
        };
        let tab = CredentialRecord {
            verifier: verifier(secret),
            principal: TAB.to_owned(),
            issued_at: now,
            generation: ticket.generation.saturating_add(1),
            first_use_by: None,
            ..ticket.clone()
        };
        ticket.revoked_at = Some(now);
        ticket.first_use_by = None;
        self.credentials.push(tab);
        true
    }
}

impl TokenStore {
    /// Whether a guest's ticket, used or not, is `ticket`.
    pub(super) fn has_guest_ticket(&self, ticket: &[u8]) -> bool {
        self.file.ticket(ticket).is_some()
    }

    fn tab_state(&self, id: &str, now: Timestamp) -> TabState {
        let all = self.file.credentials.iter().filter(|one| one.id == id);
        // A ticket that was used is taken back too, and the tab comes after it.
        match all.max_by_key(|one| one.generation) {
            Some(one) if one.revoked_at.is_some() => TabState::Revoked,
            Some(one) if !one.is_live_at(now) => TabState::Expired,
            Some(one) if one.is_guest_ticket() => TabState::Waits,
            Some(_) => TabState::In,
            None => TabState::Revoked,
        }
    }
}

/// How far every guest in a browser is, by the id of what they have.
///
/// # Errors
///
/// The store could not be read.
pub(crate) fn guest_tabs(path: &Path) -> Result<BTreeMap<String, TabState>, AuthError> {
    let store = TokenStore::load(path)?;
    let now = Timestamp::now();
    let all = store.file.credentials.iter();
    let tabs = all.filter(|one| one.is_guest_ticket() || one.principal == TAB);
    Ok(tabs
        .map(|one| (one.id.clone(), store.tab_state(&one.id, now)))
        .collect())
}

#[cfg(test)]
mod tests {
    use jiff::SignedDuration;

    use super::super::{
        ReloadingTokenStore, list_credentials, revoke_credential, rotate_credential,
    };
    use super::*;

    type Outcome = Result<(), Box<dyn std::error::Error>>;

    const TAB_ONE: [u8; 32] = [1; 32];
    const TAB_TWO: [u8; 32] = [2; 32];

    struct Place {
        path: std::path::PathBuf,
        store: ReloadingTokenStore,
        _dir: tempfile::TempDir,
    }

    impl Place {
        fn new() -> Result<Self, Box<dyn std::error::Error>> {
            let dir = tempfile::tempdir()?;
            let path = dir.path().join("remote-tokens");
            let store = ReloadingTokenStore::load(path.clone())?;
            Ok(Self {
                path,
                store,
                _dir: dir,
            })
        }

        fn mint(
            &self,
            use_in: i64,
            ends_in: i64,
        ) -> Result<(String, Vec<u8>), Box<dyn std::error::Error>> {
            let after = |seconds| Timestamp::now() + SignedDuration::from_secs(seconds);
            let made = mint_guest_ticket(&self.path, after(use_in), after(ends_in))?;
            Ok((made.id.clone(), hex::decode(made.secret())?))
        }
    }

    #[test]
    fn a_ticket_is_used_once_and_by_one_tab() -> Outcome {
        let place = Place::new()?;
        let (id, ticket) = place.mint(600, 3600)?;
        let store = &place.store;
        assert_eq!(guest_tabs(&place.path)?.get(&id), Some(&TabState::Waits));
        assert!(store.authenticate_browser(&ticket).is_none(), "no secret");
        assert!(store.authenticate_and_touch(&ticket).is_none());
        assert!(store.trade_guest_ticket(&ticket, &ticket).is_none());
        assert!(store.trade_guest_ticket(&TAB_ONE, &TAB_TWO).is_none());

        for _ in 0..2 {
            let came = store.trade_guest_ticket(&ticket, &TAB_ONE);
            let came = came.ok_or("the same two are let in again")?;
            assert!(is_guest_tab(&came) && came.id == id, "{came:?}");
        }
        assert!(store.trade_guest_ticket(&ticket, &TAB_TWO).is_none());
        assert!(store.authenticate_browser(&TAB_TWO).is_none());
        assert!(store.authenticate_browser(&ticket).is_none());
        assert_eq!(guest_tabs(&place.path)?.get(&id), Some(&TabState::In));

        // A reload comes with the secret alone, and only to a browser's door.
        assert!(store.authenticate_browser(&TAB_ONE).is_some());
        assert!(store.authenticate_and_touch(&TAB_ONE).is_none());
        let on_disk = std::fs::read_to_string(&place.path)?;
        for secret in [&ticket[..], &TAB_ONE] {
            assert!(!on_disk.contains(&hex::encode(secret)));
        }
        Ok(())
    }

    #[test]
    fn nobody_else_gets_a_new_secret_for_it() -> Outcome {
        let place = Place::new()?;
        let (id, ticket) = place.mint(600, 3600)?;
        for came in [false, true] {
            if came {
                let tab = place.store.trade_guest_ticket(&ticket, &TAB_ONE);
                assert!(tab.is_some());
            }
            let before = std::fs::read(&place.path)?;
            let no = rotate_credential(&place.path, &id, SignedDuration::ZERO).err();
            assert!(
                no.ok_or("rotated")?
                    .to_string()
                    .contains("invite them again")
            );
            assert_eq!(std::fs::read(&place.path)?, before);
        }
        assert!(place.store.authenticate_browser(&TAB_ONE).is_some());
        Ok(())
    }

    #[test]
    fn a_reload_does_not_make_it_last_longer() -> Outcome {
        let place = Place::new()?;
        let (_, ticket) = place.mint(600, 3600)?;
        let first = place.store.trade_guest_ticket(&ticket, &TAB_ONE);
        let ends = first.ok_or("not let in")?.expires_at;
        assert!(ends.is_some());
        let again = place.store.authenticate_browser(&TAB_ONE);
        assert_eq!(again.ok_or("not let in")?.expires_at, ends);
        Ok(())
    }

    #[test]
    fn what_is_over_lets_nobody_in() -> Outcome {
        let place = Place::new()?;
        let store = &place.store;
        let (late, ticket) = place.mint(0, 3600)?;
        assert!(store.trade_guest_ticket(&ticket, &TAB_ONE).is_none());
        let (_, ticket) = place.mint(600, 0)?;
        assert!(store.trade_guest_ticket(&ticket, &TAB_ONE).is_none());

        let (unused, ticket) = place.mint(600, 3600)?;
        revoke_credential(&place.path, &unused)?;
        assert!(store.trade_guest_ticket(&ticket, &TAB_ONE).is_none());
        let (used, ticket) = place.mint(600, 3600)?;
        assert!(store.trade_guest_ticket(&ticket, &TAB_ONE).is_some());
        revoke_credential(&place.path, &used)?;
        assert!(store.trade_guest_ticket(&ticket, &TAB_ONE).is_none());
        assert!(store.authenticate_browser(&TAB_ONE).is_none());

        let states = guest_tabs(&place.path)?;
        assert_eq!(states.get(&late), Some(&TabState::Expired));
        for id in [&unused, &used] {
            assert_eq!(states.get(id), Some(&TabState::Revoked));
        }
        let listed = list_credentials(&place.path)?;
        assert!(listed.iter().any(|one| one.id == used && one.revoked));
        Ok(())
    }
}
