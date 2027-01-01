//! Minting a host join ticket: full or mail-only.

use phux_config::UplinkLink;
use phux_edge::uplink::JoinCode;
use phux_edge::workload::tickets;

use super::{
    HubFiles, Minted, inbound_entry_enabled, live_hub_endpoint, pinned_authority, reject,
    require_paired,
};
use crate::commands::host::add::registry_failure;
use crate::commands::host::hub::reload_local_hub;
use crate::commands::json_err::{CliError, codes};
use crate::commands::satellite as satellite_registry;

/// How `phux host ticket` enrolls the joining machine.
pub(crate) enum TicketMode {
    /// Full join: an `inbound://` entry with `link = "full"`.
    Full,
    /// Mail and claims only. No satellite entry.
    MailOnly,
    /// The flags contradict each other.
    Invalid(CliError),
}

impl TicketMode {
    pub(crate) fn from_flags(mail_only: bool, share_only: bool) -> Self {
        if share_only {
            Self::Invalid(super::no_shares())
        } else if mail_only {
            Self::MailOnly
        } else {
            Self::Full
        }
    }
}

pub(super) fn mint(
    name: &str,
    hub: Option<&str>,
    minutes: i64,
    mode: &TicketMode,
) -> Result<Minted, CliError> {
    mint_in(name, hub, minutes, &HubFiles::from_env(), true, mode)
}

/// A ticket that no entry points at yet.
pub(crate) struct Ticketed {
    pub(super) ticket: tickets::MintedTicket,
    pub(super) code: JoinCode,
    /// What the registry gets for a full link.
    entry: satellite_registry::NewSatellite,
    enabled: bool,
}

impl Ticketed {
    /// For a command line that writes the entry. The code is a secret until it is
    /// used.
    pub(crate) fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "name": self.code.name,
            "ticket_id": self.ticket.id,
            "expires_at": super::rfc3339(self.ticket.expires_at),
            "hub": self.code.hub,
            "ca_fingerprint": self.code.ca,
            "join_code": self.code.to_link(),
            "link": self.code.link.as_str(),
            "enabled": self.enabled,
        })
    }
}

/// A ticket for `name` that lasts `seconds`, and no entry.
pub(crate) fn ticket(
    name: &str,
    hub: Option<&str>,
    seconds: i64,
    mode: &TicketMode,
) -> Result<Ticketed, CliError> {
    ticket_in(name, hub, seconds, &HubFiles::from_env(), true, mode)
}

pub(super) fn mint_in(
    name: &str,
    hub: Option<&str>,
    minutes: i64,
    files: &HubFiles,
    adopt_inbound: bool,
    mode: &TicketMode,
) -> Result<Minted, CliError> {
    let ticketed = ticket_in(
        name,
        hub,
        minutes.saturating_mul(60),
        files,
        adopt_inbound,
        mode,
    )?;
    let registered = match mode {
        TicketMode::MailOnly => {
            satellite_registry::clear_full_join_marker_at(&files.config, &ticketed.code.name)
                .map(drop)
        }
        _ => satellite_registry::add_or_update_at(&files.config, &ticketed.entry).map(drop),
    };
    let Ticketed {
        ticket,
        code,
        enabled,
        ..
    } = ticketed;
    if let Err(err) = registered {
        // Nothing points at the ticket yet; withdraw it rather than leave a
        // live secret for an entry that was never written.
        let tickets_path = tickets::tickets_path(&files.workload.registry);
        if let Err(revoke) = tickets::revoke_ticket(&tickets_path, &ticket.id) {
            tracing::warn!(
                "could not withdraw ticket {} ({revoke}); revoke it with `phux workload revoke {}`",
                ticket.id,
                ticket.id
            );
        }
        return Err(registry_failure(err));
    }
    Ok(Minted {
        name: code.name.clone(),
        link: code.link,
        ticket,
        code,
        enabled,
        reload: reload_local_hub(),
    })
}

/// Validate everything, then mint the ticket: a bad argument or an entry in the
/// way leaves the store untouched.
fn ticket_in(
    name: &str,
    hub: Option<&str>,
    seconds: i64,
    files: &HubFiles,
    adopt_inbound: bool,
    mode: &TicketMode,
) -> Result<Ticketed, CliError> {
    let link = match mode {
        TicketMode::Invalid(why) => return Err(why.clone()),
        TicketMode::MailOnly => UplinkLink::MailOnly,
        TicketMode::Full => UplinkLink::Full,
    };
    let name = satellite_registry::registry_name(name).map_err(reject)?;
    phux_edge::workload::validate_satellite_name(&name).map_err(|err| reject(err.to_string()))?;
    require_paired(&files.config)?;
    let hub = match hub {
        Some(hub) => hub.to_owned(),
        None => live_hub_endpoint()?,
    };
    phux_edge::uplink::validate_hub_endpoint(&hub).map_err(|err| {
        CliError::new(
            codes::USAGE_ERROR,
            format!("the hub endpoint cannot go in a join code: {err}"),
            "pass --hub HOST:PORT, the QUIC address the satellite dials, with no scheme",
        )
    })?;
    let ca = pinned_authority(&files.cert)?;
    let enabled = inbound_entry_enabled(&files.config, &name, adopt_inbound)?;
    let entry = satellite_registry::NewSatellite::new(
        &name,
        phux_edge::hub::INBOUND_ENDPOINT,
        enabled,
        None,
        None,
    )
    .map_err(reject)?;
    let tickets_path = tickets::tickets_path(&files.workload.registry);
    let minted_ticket = tickets::mint_satellite_ticket(
        &tickets_path,
        &name,
        tickets::DEFAULT_CREDENTIAL_SECONDS,
        seconds,
    );
    let ticket = minted_ticket.map_err(|err| {
        CliError::new(
            codes::WORKLOAD,
            format!("could not mint a join ticket: {err}"),
            "check the state directory's permissions, then rerun",
        )
    })?;
    let code = JoinCode {
        hub,
        server_name: None,
        ca,
        name,
        ticket: ticket.secret_hex.clone(),
        link,
    };
    Ok(Ticketed {
        ticket,
        code,
        entry,
        enabled,
    })
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::super::HubFiles;
    use super::{TicketMode, mint_in};

    #[test]
    fn a_mail_only_ticket_clears_the_full_marker() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let config = dir.path().join("config.toml");
        std::fs::write(
            &config,
            "[policy]\nmode = \"paired\"\n\n[[satellites]]\nname = \"box\"\n\
             endpoint = \"inbound://\"\nlink = \"full\"\n",
        )
        .unwrap();
        let files = HubFiles {
            config,
            workload: phux_edge::workload::WorkloadPaths::with_overrides(
                Some(dir.path().join("workload-ca.pem")),
                Some(dir.path().join("workload-ca.key")),
                Some(dir.path().join("workload-keys")),
            ),
            cert: dir.path().join("remote-cert.pem"),
        };
        let issued =
            phux_edge::workload::issue_server_identity(&files.workload, &["localhost".to_owned()])
                .unwrap();
        std::fs::write(&files.cert, issued.chain_pem()).unwrap();
        mint_in(
            "box",
            Some("hub.example:8788"),
            5,
            &files,
            true,
            &TicketMode::MailOnly,
        )
        .unwrap();
        let loaded = phux_config::loader::load_from(&files.config).unwrap();
        assert_eq!(
            loaded.satellites[0].link, None,
            "the mail-only ticket path clears link = full"
        );
    }
}
