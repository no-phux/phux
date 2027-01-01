use super::*;
use crate::workload::tickets::{enroll_with_ticket, mint_ticket, tickets_path};
use crate::workload::{EnrolledFor, WorkloadPaths};

type Tested = Result<(), Box<dyn std::error::Error>>;

const PLAN: BlockKey = BlockKey::from_bytes([7; 16]);
const OTHER: BlockKey = BlockKey::from_bytes([8; 16]);
const HERE: HostKey = HostKey::from_bytes([1; 16]);
const BESIDE: HostKey = HostKey::from_bytes([2; 16]);

struct Place {
    paths: WorkloadPaths,
    tokens: PathBuf,
    _dir: tempfile::TempDir,
}

impl Place {
    fn new() -> Self {
        let dir = crate::test_support::private_tempdir();
        let paths = WorkloadPaths {
            ca_cert: dir.path().join("workload-ca.pem"),
            ca_key: dir.path().join("workload-ca.key"),
            registry: dir.path().join("workload-keys"),
        };
        let tokens = dir.path().join("remote-tokens");
        Self {
            paths,
            tokens,
            _dir: dir,
        }
    }

    fn invites(&self, block: BlockKey, name: Option<&str>) -> Result<MintedTicket, WorkloadError> {
        let whom = Invite {
            host: HERE,
            block,
            called: "plan (@7)".to_owned(),
            may: May::Type,
            name: name.map(str::to_owned),
        };
        invite(&self.paths.registry, &whom, 3600, 600)
    }

    /// Pair with that link. Gives the credential.
    fn comes(&self, ticket: &MintedTicket) -> Result<String, Box<dyn std::error::Error>> {
        self.comes_with(ticket, &rcgen::KeyPair::generate()?)
    }

    fn comes_with(
        &self,
        ticket: &MintedTicket,
        key: &rcgen::KeyPair,
    ) -> Result<String, Box<dyn std::error::Error>> {
        let csr = rcgen::CertificateParams::new(Vec::<String>::new())?.serialize_request(key)?;
        let secret = hex::decode(&ticket.secret_hex)?;
        Ok(enroll_with_ticket(&self.paths, &secret, csr.der())?.credential)
    }

    fn is_active(&self, credential: &str) -> Result<bool, WorkloadError> {
        Ok(WorkloadRegistry::load(&self.paths.registry)?
            .lookup(credential)
            .is_some())
    }

    fn state(&self, id: &str) -> Result<Option<GuestState>, WorkloadError> {
        let mut all = guests(&self.paths.registry, &self.tokens)?.into_iter();
        Ok(all.find(|guest| guest.id == id).map(|guest| guest.state))
    }
}

/// Who starts what is in a block is a program, and its link counts from when it
/// was made until it is taken back.
#[test]
fn a_link_that_starts_a_block_counts_before_it_is_used() -> Tested {
    let place = Place::new();
    let registry = &place.paths.registry;
    let starter = |block| Ok::<_, WorkloadError>(starter_of(registry, block)?.map(|one| one.id));
    place.invites(PLAN, None)?;
    assert_eq!(starter(PLAN)?, None, "who types does not start it");
    let whom = Invite {
        host: HERE,
        block: PLAN,
        called: "plan (@7)".to_owned(),
        may: May::Start,
        name: Some("nightly".to_owned()),
    };
    let ticket = invite(registry, &whom, 3600, 600)?;
    assert_eq!(starter(PLAN)?.as_ref(), Some(&ticket.id));
    assert_eq!(starter(OTHER)?, None);
    let credential = place.comes(&ticket)?;
    let records = WorkloadRegistry::load(registry)?;
    let record = records.lookup(&credential).ok_or("no record")?;
    assert_eq!(record.enrolled_for(), EnrolledFor::Automation);
    assert_eq!(starter(PLAN)?.as_ref(), Some(&ticket.id));
    end_guest(registry, &place.tokens, &ticket.id)?;
    assert_eq!(starter(PLAN)?, None);
    Ok(())
}

/// The link works once, for one block, and says who it was made for.
#[test]
fn a_guest_gets_one_block_and_a_name_that_is_marked() -> Tested {
    let place = Place::new();
    let ticket = place.invites(PLAN, Some(" Ana "))?;
    assert_eq!(place.state(&ticket.id)?, Some(GuestState::Invited));
    let credential = place.comes(&ticket)?;
    assert!(place.comes(&ticket).is_err(), "it works twice");
    assert_eq!(place.state(&ticket.id)?, Some(GuestState::Active));

    let registry = WorkloadRegistry::load(&place.paths.registry)?;
    let record = registry.lookup(&credential).ok_or("no record")?;
    assert_eq!(record.scopes(), [format!("observe,input@resource:{PLAN}")]);
    assert_eq!(record.subject.as_deref(), Some("Ana (guest)"));
    assert_eq!(record.enrolled_for(), EnrolledFor::Human);
    Ok(())
}

/// A phux from before guests reads the others' tickets and the records.
#[test]
fn an_older_phux_reads_everything_but_the_guests() -> Tested {
    let place = Place::new();
    place.comes(&place.invites(PLAN, Some("Ana"))?)?;
    let path = tickets_path(&place.paths.registry);
    assert!(!path.exists(), "a guest is among the other tickets");
    mint_ticket(&path, vec!["observe@global".to_owned()], 3600, 600)?;
    assert!(!std::fs::read_to_string(&path)?.contains("guest"));
    // Whatever a released phux knows of a record, and nothing new.
    let records: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&place.paths.registry)?)?;
    let record = records["credentials"][0].as_object().ok_or("no record")?;
    let fields: Vec<_> = record.keys().map(String::as_str).collect();
    assert_eq!(
        fields,
        [
            "id",
            "public_key",
            "scopes",
            "expires_at",
            "revoked_at",
            "principal",
            "subject"
        ]
    );
    Ok(())
}

#[test]
fn a_guest_is_ended_before_and_after_they_came() -> Tested {
    let place = Place::new();
    let [unused, used] = [
        place.invites(PLAN, Some("Ana"))?,
        place.invites(PLAN, Some("Ben"))?,
    ];
    let credential = place.comes(&used)?;
    for ticket in [&unused, &used] {
        assert!(end_guest(&place.paths.registry, &place.tokens, &ticket.id)?);
        assert!(!end_guest(
            &place.paths.registry,
            &place.tokens,
            &ticket.id
        )?);
        assert_eq!(place.state(&ticket.id)?, Some(GuestState::Revoked));
    }
    assert!(place.comes(&unused).is_err(), "a link that was taken back");
    assert!(!place.is_active(&credential)?);
    Ok(())
}

/// Who has a key here and uses a guest's link with it keeps what they had.
#[test]
fn a_guest_does_not_take_a_key_that_is_enrolled_along() -> Tested {
    let place = Place::new();
    let registry = &place.paths.registry;
    let key = rcgen::KeyPair::generate()?;
    let own = mint_ticket(
        &tickets_path(registry),
        vec!["observe@global".to_owned()],
        3600,
        600,
    )?;
    let own = place.comes_with(&own, &key)?;
    let invited = place.invites(PLAN, Some("Ana"))?;
    assert!(place.comes_with(&invited, &key).is_err());
    end_guest(registry, &place.tokens, &invited.id)?;
    end_guests(registry, &place.tokens, HERE, |_| true)?;
    assert!(place.is_active(&own)?);
    Ok(())
}

/// Revoked between the two steps of an enrollment.
#[test]
fn who_was_ended_while_they_came_is_not_let_in() -> Tested {
    let place = Place::new();
    let ticket = place.invites(PLAN, None)?;
    let credential = place.comes(&ticket)?;
    change(&place.paths.registry, &ticket.id, |ticket| {
        ticket.revoked_at = Some(1);
    })?;
    assert!(came(&place.paths.registry, &ticket.id, &credential).is_err());
    assert!(!place.is_active(&credential)?);
    Ok(())
}

/// The ticket was taken back, and then the credential could not be.
#[test]
fn who_is_only_half_ended_is_not_called_revoked() -> Tested {
    let place = Place::new();
    let registry = &place.paths.registry;
    let ticket = place.invites(PLAN, None)?;
    let credential = place.comes(&ticket)?;
    change(registry, &ticket.id, |ticket| {
        ticket.revoked_at = Some(1);
    })?;
    assert_eq!(place.state(&ticket.id)?, Some(GuestState::Active));
    assert_eq!(end_guests(registry, &place.tokens, HERE, |_| false)?, 1);
    assert!(!place.is_active(&credential)?);
    assert_eq!(place.state(&ticket.id)?, Some(GuestState::Revoked));
    Ok(())
}

/// Whoever comes late has no more time for it.
#[test]
fn a_credential_ends_when_it_was_said_to() -> Tested {
    let place = Place::new();
    let ticket = place.invites(PLAN, None)?;
    let until = Timestamp::now().as_second() + 5;
    change(&place.paths.registry, &ticket.id, |ticket| {
        if let Some(guest) = &mut ticket.guest {
            guest.until = until;
        }
    })?;
    let credential = place.comes(&ticket)?;
    let registry = WorkloadRegistry::load(&place.paths.registry)?;
    let record = registry.lookup(&credential).ok_or("no record")?;
    assert_eq!(record.expires_at, Some(until));
    Ok(())
}

#[test]
fn guests_end_with_their_block_and_no_others_do() -> Tested {
    let place = Place::new();
    let gone = place.invites(PLAN, Some("Ana"))?;
    let invited = place.invites(PLAN, Some("Ben"))?;
    let stays = place.invites(OTHER, Some("Ana"))?;
    let [gone, stays] = [place.comes(&gone)?, place.comes(&stays)?];
    let registry = &place.paths.registry;
    // Another server of the same user has none of these blocks.
    assert_eq!(end_guests(registry, &place.tokens, BESIDE, |_| true)?, 0);
    assert_eq!(
        end_guests(registry, &place.tokens, HERE, |block| block == PLAN)?,
        2
    );
    assert_eq!(
        end_guests(registry, &place.tokens, HERE, |block| block == PLAN)?,
        0
    );
    assert!(!place.is_active(&gone)?);
    assert!(place.comes(&invited).is_err());
    assert!(place.is_active(&stays)?);
    Ok(())
}

#[test]
fn a_guest_is_never_called_like_somebody_else() -> Tested {
    let place = Place::new();
    for name in [
        "",
        " ",
        "owner",
        "OWNER",
        "Claude",
        "codex",
        "you",
        "phux",
        "Ana (guest)",
        "a\u{202e}b",
        "a\nb",
        "a\u{1b}[2J",
        "\u{3164}",
        "-ana",
        &"a".repeat(41),
    ] {
        let no = place.invites(PLAN, Some(name));
        assert!(matches!(no, Err(WorkloadError::Guest(_))), "{name:?}");
    }
    for name in ["Ana", "Zoë O'Neil", "李雷", "ana-phone_2."] {
        place.invites(PLAN, Some(name))?;
    }
    assert!(place.invites(PLAN, Some("ANA")).is_err(), "two of one name");
    place.invites(OTHER, Some("Ana"))?;
    Ok(())
}

/// A link for a program has a token too, and its guest a credential.
#[test]
fn who_is_only_half_ended_is_finished_when_the_other_store_is_broken() -> Tested {
    let place = Place::new();
    let registry = &place.paths.registry;
    let ticket = place.invites(PLAN, None)?;
    guest_came_with(registry, &ticket.id, "a-token")?;
    let credential = place.comes(&ticket)?;
    change(registry, &ticket.id, |ticket| {
        ticket.revoked_at = Some(1);
    })?;
    std::fs::write(&place.tokens, "{")?;
    assert!(place.is_active(&credential)?);
    drop(end_guests(registry, &place.tokens, HERE, |_| false));
    assert!(!place.is_active(&credential)?);
    Ok(())
}
