//! Makes the credential, and the ticket with which a device enrolls.

use super::present::LinkOutput;

/// Why phone enrollment refuses a server certificate no workload CA issued.
pub(super) const ENROLL_NEEDS_AUTHORITY: &str = "phone enrollment needs a server certificate issued by its \
     workload CA, but this certificate predates the CA or was supplied separately; nothing was \
     minted. `phux workload authority --rotate` then `phux upgrade` repairs an auto-provisioned \
     legacy certificate, but rotates the CA: every paired device must re-pair and every workload \
     credential must re-enroll. Operator-supplied certificates must be replaced by their owner. \
     `--no-enroll` mints a link for a device that is already enrolled";

pub(super) const ENROLL_NEEDS_QUIC: &str = "phone pairing needs a device-dialable QUIC listener to enroll \
     its certificate; none was minted. Bind one with `phux server --quic ADDR` (or use the \
     overlay auto-listener), then retry. A loopback or wildcard bind without an overlay \
     address cannot be advertised to a phone. `--no-enroll` mints a link for a device that is \
     already enrolled";

/// Mint a credential, reporting failures on stderr (`None` means exit with
/// failure). `replace_token` revokes the matching old bearer in the same
/// rewrite.
pub(super) fn mint_pairing_credential(
    tokens: &std::path::Path,
    replace_token: Option<&str>,
    output: LinkOutput<'_>,
) -> Option<phux_server::auth::MintedCredential> {
    let (expires_at, first_use_by) = (output.expires_at, output.first_use_by);
    let minted = if replace_token.is_none() && expires_at.is_none() && first_use_by.is_none() {
        phux_server::auth::mint_token(tokens)
    } else {
        phux_server::auth::mint_terminal_credential(tokens, replace_token, expires_at, first_use_by)
    };
    let minted = match minted {
        Ok(minted) => minted,
        Err(err) => {
            error!("pair: failed to mint token: {err}");
            return None;
        }
    };
    if !minted.is_durable() {
        warn!(
            "pair: credential is active, but the store directory could not be synced; do not retry pairing"
        );
    }
    Some(minted)
}

/// Mint the single-use enrollment ticket a `--enroll` link carries,
/// with the ceiling `phux host add` enrolls with. `None` after
/// reporting a failure.
pub(super) fn mint_enrollment_ticket() -> Option<phux_server::workload::tickets::MintedTicket> {
    use phux_server::workload::tickets;
    let paths = phux_server::workload::WorkloadPaths::from_env();
    match tickets::mint_ticket(
        &tickets::tickets_path(&paths.registry),
        vec![crate::commands::enroll::HOST_ADD_WORKLOAD_SCOPE.to_owned()],
        tickets::DEFAULT_CREDENTIAL_SECONDS,
        tickets::DEFAULT_TICKET_SECONDS,
    ) {
        Ok(ticket) => Some(ticket),
        Err(err) => {
            error!("pair: could not mint an enrollment ticket: {err}");
            None
        }
    }
}
