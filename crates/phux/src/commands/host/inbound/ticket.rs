//! Minting a host join ticket: full, mail-only, or share-only.

use std::path::Path;

use phux_config::UplinkLink;
use phux_protocol::share::{ShareAccess, ShareGrammarError, ShareScope};
use phux_server::uplink::JoinCode;
use phux_server::workload::tickets;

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
    /// Mail and claims only. No satellite entry, so no share marker.
    MailOnly,
    /// A share credential. `ttl: None` lasts until revoked.
    Share {
        /// `ro` or `rw`.
        access: ShareAccess,
        /// Grant lifetime in seconds. `None` is `--no-expiry`.
        ttl: Option<i64>,
    },
    /// The flags contradict each other.
    Invalid(CliError),
}

impl TicketMode {
    pub(crate) fn from_flags(
        mail_only: bool,
        share_only: bool,
        access: Option<&str>,
        ttl: Option<&str>,
        no_expiry: bool,
    ) -> Self {
        if mail_only && share_only {
            return Self::Invalid(CliError::new(
                codes::USAGE_ERROR,
                "--mail-only and --share-only are different joins",
                "pass one of them",
            ));
        }
        if !share_only && (access.is_some() || ttl.is_some() || no_expiry) {
            return Self::Invalid(CliError::new(
                codes::USAGE_ERROR,
                "--access, --ttl, and --no-expiry belong to --share-only",
                "pass --share-only NAME[/prefix], or drop those flags",
            ));
        }
        if !share_only {
            return if mail_only {
                Self::MailOnly
            } else {
                Self::Full
            };
        }
        if no_expiry && ttl.is_some() {
            return Self::Invalid(CliError::new(
                codes::USAGE_ERROR,
                "--no-expiry and --ttl cannot both be set",
                "pass --no-expiry for a named machine, or --ttl up to 12h",
            ));
        }
        let access = match access {
            None | Some("rw") => ShareAccess::ReadWrite,
            Some("ro" | "read") => ShareAccess::Read,
            Some(_) => {
                return Self::Invalid(CliError::new(
                    codes::USAGE_ERROR,
                    "--access is ro or rw",
                    "pass --access ro or --access rw",
                ));
            }
        };
        let ttl = match ttl {
            None if no_expiry => None,
            None => Some(phux_server::workload::DEFAULT_SHARE_TTL_SECONDS),
            Some(text) => match crate::commands::share::parse_ttl(text) {
                Ok(seconds) => Some(seconds),
                Err(err) => return Self::Invalid(err),
            },
        };
        Self::Share { access, ttl }
    }
}

pub(super) fn issue_ticket(
    tickets_path: &Path,
    name: &str,
    ticket_seconds: i64,
    mode: &TicketMode,
    share_grant: Option<String>,
) -> Result<tickets::MintedTicket, phux_server::workload::WorkloadError> {
    match mode {
        TicketMode::Share { ttl, .. } => {
            let Some(grant) = share_grant else {
                return Err(phux_server::workload::WorkloadError::Malformed(
                    "a share ticket names its grant".to_owned(),
                ));
            };
            let grants = vec![grant];
            match ttl {
                None => tickets::mint_durable_share_ticket(tickets_path, grants, ticket_seconds),
                Some(seconds) => {
                    tickets::mint_share_ticket(tickets_path, grants, *seconds, ticket_seconds)
                }
            }
        }
        TicketMode::Full | TicketMode::MailOnly | TicketMode::Invalid(_) => {
            tickets::mint_satellite_ticket(
                tickets_path,
                name,
                tickets::DEFAULT_CREDENTIAL_SECONDS,
                ticket_seconds,
            )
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

pub(super) fn mint_in(
    name: &str,
    hub: Option<&str>,
    minutes: i64,
    files: &HubFiles,
    adopt_inbound: bool,
    mode: &TicketMode,
) -> Result<Minted, CliError> {
    let (name, share_grant) = match &mode {
        TicketMode::Share { access, .. } => {
            let scope = ShareScope::from_target(*access, name).map_err(share_grammar)?;
            (scope.share.as_str().to_owned(), Some(scope.to_string()))
        }
        TicketMode::Invalid(_) => {
            return Err(CliError::new(
                codes::USAGE_ERROR,
                "the ticket flags contradict each other",
                "pass one join mode",
            ));
        }
        TicketMode::Full | TicketMode::MailOnly => (
            satellite_registry::registry_name(name).map_err(reject)?,
            None,
        ),
    };
    phux_server::workload::validate_satellite_name(&name).map_err(|err| reject(err.to_string()))?;
    require_paired(&files.config)?;
    let hub = match hub {
        Some(hub) => hub.to_owned(),
        None => live_hub_endpoint()?,
    };
    phux_server::uplink::validate_hub_endpoint(&hub).map_err(|err| {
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
        phux_server::hub::INBOUND_ENDPOINT,
        enabled,
        None,
        None,
    )
    .map_err(reject)?;
    let tickets_path = tickets::tickets_path(&files.workload.registry);
    let ticket_seconds = minutes.saturating_mul(60);
    let minted_ticket = issue_ticket(&tickets_path, &name, ticket_seconds, mode, share_grant);
    let ticket = minted_ticket.map_err(|err| {
        CliError::new(
            codes::WORKLOAD,
            format!("could not mint a join ticket: {err}"),
            "check the state directory's permissions, then rerun",
        )
    })?;
    let link = match mode {
        TicketMode::MailOnly => UplinkLink::MailOnly,
        TicketMode::Share { .. } => UplinkLink::ShareOnly,
        TicketMode::Full | TicketMode::Invalid(_) => UplinkLink::Full,
    };
    let registered = if matches!(mode, TicketMode::Full) {
        satellite_registry::add_or_update_at(&files.config, &entry).map(drop)
    } else if matches!(mode, TicketMode::MailOnly) {
        satellite_registry::clear_full_join_marker_at(&files.config, &name).map(drop)
    } else {
        Ok(())
    };
    if let Err(err) = registered {
        // Nothing points at the ticket yet; withdraw it rather than leave a
        // live secret for an entry that was never written.
        if let Err(revoke) = tickets::revoke_ticket(&tickets_path, &ticket.id) {
            tracing::warn!(
                "could not withdraw ticket {} ({revoke}); revoke it with `phux workload revoke {}`",
                ticket.id,
                ticket.id
            );
        }
        return Err(registry_failure(err));
    }
    let code = JoinCode {
        hub,
        server_name: None,
        ca,
        name: name.clone(),
        ticket: ticket.secret_hex.clone(),
        link,
    };
    Ok(Minted {
        name,
        ticket,
        code,
        enabled,
        link,
        reload: reload_local_hub(),
    })
}

fn share_grammar(error: ShareGrammarError) -> CliError {
    CliError::new(
        codes::USAGE_ERROR,
        error.to_string(),
        "pass --share-only NAME or NAME/prefix: the name is 1 to 64 of a-z, 0-9, and '-', and the prefix stays inside that folder",
    )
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
            workload: phux_server::workload::WorkloadPaths::with_overrides(
                Some(dir.path().join("workload-ca.pem")),
                Some(dir.path().join("workload-ca.key")),
                Some(dir.path().join("workload-keys")),
            ),
            cert: dir.path().join("remote-cert.pem"),
        };
        let issued = phux_server::workload::issue_server_identity(
            &files.workload,
            &["localhost".to_owned()],
        )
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
