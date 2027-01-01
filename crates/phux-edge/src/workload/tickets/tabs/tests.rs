use std::path::PathBuf;

use phux_core::block::HostKey;

use super::*;
use crate::auth::{ReloadingTokenStore, is_guest_tab};
use crate::workload::tickets::{GuestState, end_guest, end_guests, guests};

type Tested<T = ()> = Result<T, Box<dyn std::error::Error>>;

const PLAN: BlockKey = BlockKey::from_bytes([7; 16]);
const HERE: HostKey = HostKey::from_bytes([1; 16]);
const SECRET: [u8; 32] = [5; 32];

struct Place {
    registry: PathBuf,
    tokens: PathBuf,
    _dir: tempfile::TempDir,
}

impl Place {
    fn new() -> Self {
        let dir = crate::test_support::private_tempdir();
        Self {
            registry: dir.path().join("workload-keys"),
            tokens: dir.path().join("remote-tokens"),
            _dir: dir,
        }
    }

    fn invites(&self, may: May, seconds: i64) -> Result<MintedTicket, WorkloadError> {
        let whom = Invite {
            host: HERE,
            block: PLAN,
            called: "plan (@7)".to_owned(),
            may,
            name: Some("Ana".to_owned()),
        };
        invite_to_browser(&self.registry, &self.tokens, &whom, seconds, 600)
    }

    /// Use the ticket up. Gives the id of what the tab has.
    fn comes(&self, ticket: &MintedTicket) -> Tested<Option<String>> {
        let store = ReloadingTokenStore::load(self.tokens.clone())?;
        let came = store.trade_guest_ticket(&hex::decode(&ticket.secret_hex)?, &SECRET);
        assert!(came.as_ref().is_none_or(is_guest_tab));
        Ok(came.map(|came| came.id))
    }

    fn scope(&self, bearer: &str) -> Option<String> {
        tab_of(&self.registry, bearer).map(|tab| tab.scope())
    }

    fn state(&self, id: &str) -> Tested<GuestState> {
        let mut all = guests(&self.registry, &self.tokens)?.into_iter();
        let guest = all.find(|guest| guest.id == id);
        Ok(guest.ok_or("no such guest")?.state)
    }
}

/// `None`: no policy. Then whether there is an organization, and a variable.
#[test]
fn who_types_in_a_browser_is_decided_in_one_place() {
    for (policy, has_organization, names_authority, types) in [
        // Every server that others reach has an authority of its own.
        (None, false, false, true),
        (None, true, false, false),
        (None, false, true, false),
        (None, true, true, false),
        (Some(false), false, false, false),
        (Some(false), true, true, false),
        (Some(true), false, false, true),
        (Some(true), true, false, true),
        (Some(true), false, true, true),
        (Some(true), true, true, true),
    ] {
        let machine = Machine {
            policy,
            has_organization,
            names_authority,
        };
        assert_eq!(machine.lets_type(), types, "{machine:?}");
    }
}

/// When the link is made, and at every dial after that.
#[test]
fn an_organization_lets_them_only_look() -> Tested {
    let place = Place::new();
    let typing = place.invites(May::Type, 3600)?;
    let tab = place.comes(&typing)?.ok_or("not let in")?;
    assert!(place.scope(&tab).is_some());

    let roots = place.registry.with_file_name("workload-org-roots");
    std::fs::create_dir(&roots)?;
    std::fs::write(roots.join("acme.pem"), "")?;
    assert_eq!(place.scope(&tab), None);
    end_guest(&place.registry, &place.tokens, &typing.id)?;
    let refused = place.invites(May::Type, 3600);
    assert!(matches!(refused, Err(WorkloadError::Guest(why)) if why == ONLY_LOOKS));

    let looking = place.invites(May::Look, 3600)?;
    let tab = place.comes(&looking)?.ok_or("not let in")?;
    assert_eq!(place.scope(&tab), Some(format!("observe@resource:{PLAN}")));
    Ok(())
}

#[test]
fn a_guest_in_a_browser_is_on_the_list_and_has_one_block() -> Tested {
    let place = Place::new();
    assert!(place.invites(May::Start, 3600).is_err());
    assert!(!place.tokens.exists(), "nothing was made for it");

    let ticket = place.invites(May::Type, 3600)?;
    assert_eq!(place.state(&ticket.id)?, GuestState::Invited);
    let before = std::fs::read(&place.tokens)?;
    assert!(place.invites(May::Type, 3600).is_err(), "the name is taken");
    assert_eq!(
        std::fs::read(&place.tokens)?,
        before,
        "nothing is left of it"
    );
    let tab = place.comes(&ticket)?.ok_or("not let in")?;
    let now = tab_of(&place.registry, &tab).ok_or("not a guest")?;
    assert_eq!(now.subject, "Ana (guest)");
    assert_eq!(now.scope(), format!("observe,input@resource:{PLAN}"));
    assert_eq!(place.state(&ticket.id)?, GuestState::Active);
    assert!(place.scope("somebody else").is_none());

    // The entry has nothing that a phux from before can't read.
    let path = place.registry.with_file_name("guests");
    let entries: serde_json::Value = serde_json::from_slice(&std::fs::read(path)?)?;
    let entry = entries["tickets"][0]["guest"].as_object();
    let mut fields: Vec<_> = entry.ok_or("no entry")?.keys().collect();
    fields.sort();
    assert_eq!(
        fields,
        [
            "bearer", "block", "called", "host", "may", "subject", "until"
        ]
    );
    Ok(())
}

#[test]
fn they_come_for_a_day_at_most() -> Tested {
    let place = Place::new();
    let year = place.invites(May::Look, 365 * TAB_SECONDS)?;
    let ends = |id: &str| -> Tested<i64> {
        place.comes(&year)?;
        let mut all = guests(&place.registry, &place.tokens)?.into_iter();
        Ok(all.find(|guest| guest.id == id).ok_or("no guest")?.until)
    };
    let latest = Timestamp::now().as_second() + TAB_SECONDS;
    assert!(ends(&year.id)? <= latest);
    Ok(())
}

/// Whichever of the two files was written, they don't come in again.
#[test]
fn it_ends_in_both_files_or_in_either() -> Tested {
    for by_older_phux in [false, true] {
        let place = Place::new();
        let ticket = place.invites(May::Type, 3600)?;
        let tab = place.comes(&ticket)?.ok_or("not let in")?;
        if by_older_phux {
            // It knows of the list alone.
            guests::ends::end_entry(&place.registry, &ticket.id, Timestamp::now().as_second())?;
            assert_eq!(place.scope(&tab), None);
            assert_eq!(place.state(&ticket.id)?, GuestState::Active, "to finish");
            let ended = end_guests(&place.registry, &place.tokens, HERE, |_| false)?;
            assert_eq!(ended, 1);
        } else {
            let ended = end_guests(&place.registry, &place.tokens, HERE, |block| block == PLAN)?;
            assert_eq!(ended, 1);
        }
        assert_eq!(place.scope(&tab), None);
        assert_eq!(place.comes(&ticket)?, None, "the same two are not let in");
        assert_eq!(place.state(&ticket.id)?, GuestState::Revoked);
    }
    Ok(())
}

/// What the tab has gives nothing by itself, to this phux or to one from
/// before: the pairing store names no right of theirs.
#[test]
fn without_the_list_a_tab_has_nothing() -> Tested {
    let place = Place::new();
    let ticket = place.invites(May::Type, 3600)?;
    let tab = place.comes(&ticket)?.ok_or("not let in")?;
    let stored: serde_json::Value = serde_json::from_slice(&std::fs::read(&place.tokens)?)?;
    let stored = stored["credentials"].as_array().ok_or("no credentials")?;
    assert_eq!(stored.len(), 2, "the ticket and the tab");
    assert!(
        stored
            .iter()
            .all(|one| one["scopes"] == serde_json::json!([]))
    );

    let list = place.registry.with_file_name("guests");
    let away = place.registry.with_file_name("away");
    std::fs::rename(&list, &away)?;
    assert_eq!(place.scope(&tab), None, "it is gone");
    std::fs::write(&list, "{")?;
    assert_eq!(place.scope(&tab), None, "it can't be read");
    std::fs::rename(&away, &list)?;
    assert!(place.scope(&tab).is_some());
    Ok(())
}

/// The list says it: what they have there counts for nothing without it.
#[test]
fn they_end_with_their_block_also_when_the_other_store_is_broken() -> Tested {
    let place = Place::new();
    let ticket = place.invites(May::Type, 3600)?;
    let tab = place.comes(&ticket)?.ok_or("not let in")?;
    assert!(place.scope(&tab).is_some());
    let away = place.tokens.with_file_name("away");
    std::fs::rename(&place.tokens, &away)?;
    std::fs::write(&place.tokens, "{")?;
    assert_eq!(place.state(&ticket.id)?, GuestState::Active);
    let ended = end_guests(&place.registry, &place.tokens, HERE, |block| block == PLAN);
    assert!(ended.is_err(), "it is said that this is not done");
    assert_eq!(place.scope(&tab), None);
    assert_eq!(place.state(&ticket.id)?, GuestState::Revoked);

    std::fs::rename(&away, &place.tokens)?;
    assert_eq!(place.state(&ticket.id)?, GuestState::Active, "to finish");
    assert_eq!(
        end_guests(&place.registry, &place.tokens, HERE, |_| false)?,
        1
    );
    assert_eq!(place.state(&ticket.id)?, GuestState::Revoked);
    Ok(())
}
