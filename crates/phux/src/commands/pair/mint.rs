//! The `phux pair` entry point and the mint it runs: settle the flags,
//! check the door is open, then mint and present the credential.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_config::machine_policy::Feature;

use super::addresses::{link_refusal, resolve_pair_addresses};
use super::fresh::{
    ENROLL_NEEDS_AUTHORITY, ENROLL_NEEDS_QUIC, mint_enrollment_ticket, mint_pairing_credential,
};
use super::identity::{provision_pairing_certificate, resolve_certificate_paths};
use super::manage::run_credential_action;
use super::paired_mode::bound_remote_listener;
use super::present::{
    LinkOutput, phone_enrollment_requested, prepare_secret_file, present_listener_credential,
    shows_default_qr,
};
use super::relay_link::mint_relay_link;
use super::{Door, Lifetime, PairAction, RelayRoute};

/// Validate the advertised WebSocket URL before `--enable` can rebind the
/// server or a mint can change the credential store.
#[derive(Debug, Clone)]
pub(crate) struct PairHost(pub(super) String);

impl std::str::FromStr for PairHost {
    type Err = &'static str;

    fn from_str(host: &str) -> Result<Self, Self::Err> {
        let url = if host.contains("://") {
            host.to_owned()
        } else {
            format!("wss://{host}")
        };
        phux_dial::ws::WsTarget::parse(&url)
            .map_err(|_| "expected HOST:PORT or a ws:// or wss:// URL")?;
        Ok(Self(url))
    }
}

/// Mint a token into the store and print it with the certificate
/// fingerprint. Defaults are the shared paths the server reads, and
/// the certificate is provisioned if absent. Nothing is minted unless the
/// server on `socket` has a remote listener bound. With a
/// reachable wss listener the credentials are also printed as a connect
/// link, followed on a terminal by its QR unless `--no-qr`; `--qr` is the
/// camera form, the QR alone. With `relay` the credential is minted for a
/// relay route instead ([`mint_relay_link`]), and with `iroh` for the
/// server's iroh endpoint.
pub(crate) fn run(args: crate::commands::PairArgs, socket: Option<PathBuf>) -> ExitCode {
    let crate::commands::PairArgs {
        action,
        tokens,
        cert,
        qr,
        secret_file,
        expires,
        no_qr,
        host,
        name,
        json,
        replace_token,
        relay_route,
        relay,
        enroll,
        no_enroll,
        reusable,
        enable,
        iroh,
        confirm,
        only,
        may,
        as_name,
        browser,
        yes,
    } = args;
    let enroll = enroll || confirm || only.is_some();
    let socket = socket.unwrap_or_else(phux_config::socket::default_socket_path);
    // Rotating hands out a new secret too.
    if matches!(
        action,
        None | Some(PairAction::Rotate { .. } | PairAction::Confirm { .. })
    ) && let Some(err) = crate::commands::locked::locked(Feature::Pairing)
    {
        return crate::commands::json_err::emit(json, &err, 2);
    }
    let guest = only.map(|only| super::guest::invite(&only, may, as_name, &socket));
    let guest = match guest.transpose() {
        Ok(guest) => guest,
        Err(code) => return code,
    };
    if let Some(whom) = guest.as_ref().filter(|_| browser) {
        return super::browser::run(&super::browser::Asked {
            whom,
            socket: &socket,
            tokens: &tokens.unwrap_or_else(tokens_path),
            host: host.as_ref(),
            expires,
            yes,
            json,
        });
    }
    let door = match (relay_route, iroh) {
        (Some(route), _) => Door::Relay {
            route: RelayRoute { route, relay },
            enroll,
        },
        (None, true) => Door::Iroh { enroll },
        (None, false) => Door::Listener { enroll },
    };
    run_pair(
        action,
        socket,
        tokens,
        cert,
        qr,
        secret_file,
        expires,
        no_qr,
        host,
        name,
        json,
        replace_token,
        door,
        enable,
        Lifetime {
            reusable,
            no_enroll,
            confirm,
        },
        guest,
    )
}

/// Where the pairing store is, if nobody says: `PHUX_WS_TOKENS`, or beside the
/// rest of the state.
pub(crate) fn tokens_path() -> PathBuf {
    std::env::var_os("PHUX_WS_TOKENS")
        .map_or_else(phux_server::auth::default_token_store_path, PathBuf::from)
}

/// The mint behind [`run`], with the parsed flags settled into a door and
/// a lifetime.
#[allow(
    clippy::needless_pass_by_value,
    reason = "CLI entry point owns the args clap dispatch hands it; taking them by value keeps the call site clean"
)]
#[allow(
    clippy::too_many_arguments,
    clippy::fn_params_excessive_bools,
    reason = "the existing mint options remain flat for CLI compatibility while the optional action selects lifecycle operations"
)]
fn run_pair(
    action: Option<PairAction>,
    socket: PathBuf,
    tokens: Option<PathBuf>,
    cert: Option<PathBuf>,
    qr: bool,
    secret_file: Option<PathBuf>,
    expires: Option<super::Expiry>,
    no_qr: bool,
    host: Option<PairHost>,
    name: Option<String>,
    json: bool,
    replace_token: Option<String>,
    door_kind: Door,
    enable: bool,
    lifetime: Lifetime,
    guest: Option<super::guest::Whom>,
) -> ExitCode {
    let tokens = tokens.unwrap_or_else(tokens_path);
    if let Some(action) = action {
        return run_credential_action(&tokens, action, json);
    }
    if json && (secret_file.is_some() || qr) {
        return crate::commands::json_err::emit(
            json,
            &crate::commands::json_err::CliError::new(
                crate::commands::json_err::codes::USAGE_ERROR,
                "pair: --json prints the bearer and cannot combine with --qr or --secret-file",
                "",
            ),
            2,
        );
    }
    if let Some(path) = secret_file.as_deref()
        && let Err(err) = prepare_secret_file(path)
    {
        return super::paired_mode::refuse(json, &err);
    }
    let expires_for = expires.map(|expiry| jiff::SignedDuration::from_secs(expiry.secs_i64()));
    let expires_label = expires.map(|expiry| expiry.to_string());
    let certificate = resolve_certificate_paths(cert);

    // Everything that could make the credential useless is settled before
    // the store is touched. The store's own refusal comes first, in the
    // words a failed mint uses (a retired legacy store names its remedy).
    if let Err(err) = phux_server::auth::TokenStore::load(&tokens) {
        return super::paired_mode::refuse(json, &format!("failed to mint token: {err}"));
    }
    let expires_at = expires_for.map(|duration| jiff::Timestamp::now() + duration);
    let first_use_by = lifetime.first_use_by(expires_at.is_some(), json, &door_kind);
    let output = LinkOutput {
        name: name.as_deref(),
        qr,
        default_qr: shows_default_qr(
            qr || no_qr || json || secret_file.is_some(),
            std::io::IsTerminal::is_terminal(&std::io::stdout()),
        ),
        json,
        secret_file: secret_file.as_deref(),
        expires_at,
        expires_label: expires_label.as_deref(),
        first_use_by,
        no_enroll: lifetime.no_enroll,
        confirm: lifetime.confirm,
        guest: guest.as_ref(),
    };
    let at = MintAt {
        socket: &socket,
        tokens: &tokens,
        host: host.as_ref(),
        output,
        replace: replace_token.as_deref(),
    };
    let enroll = match at.mint_elsewhere(door_kind) {
        ControlFlow::Break(code) => return code,
        ControlFlow::Continue(enroll) => enroll,
    };
    let live = match bound_remote_listener(&socket, enable, json) {
        Ok(live) => live,
        Err(code) => return code,
    };
    let addresses = resolve_pair_addresses(host.as_ref(), live);
    // Both explicit camera QR and a QR shown by default must enroll a new
    // phone. With no link there is no default QR; ordinary mints still work.
    let enroll = phone_enrollment_requested(enroll, output, addresses.server_url.is_some());
    let refusal = link_refusal(
        host.as_ref(),
        qr,
        &addresses.live,
        addresses.server_url.as_deref(),
    )
    .or_else(|| {
        let camera = qr || (output.default_qr && addresses.server_url.is_some());
        (enroll && !addresses.enrollment_endpoint_ready(camera))
            .then(|| ENROLL_NEEDS_QUIC.to_owned())
    });
    if let Some(refusal) = refusal {
        return super::paired_mode::refuse(json, &refusal);
    }
    provision_pairing_certificate(&certificate, &addresses.advertised);
    // A device enrolls trusting the CA its link pins and never learns one,
    // so a certificate no workload CA issued has nothing to give
    // it. Refused before anything is minted.
    if enroll
        && phux_server::transport::tls::presented_authority(&certificate.cert)
            .ok()
            .flatten()
            .is_none()
    {
        return super::paired_mode::refuse(json, ENROLL_NEEDS_AUTHORITY);
    }

    let Some((minted, ticket)) =
        mint_pairing_bundle(&tokens, replace_token.as_deref(), output, enroll)
    else {
        return ExitCode::FAILURE;
    };
    present_listener_credential(
        &minted,
        ticket.as_ref(),
        &tokens,
        &certificate,
        &addresses,
        output,
    )
}

/// Where a mint's credential is presented, settled before the door is.
struct MintAt<'a> {
    socket: &'a Path,
    tokens: &'a Path,
    host: Option<&'a PairHost>,
    output: LinkOutput<'a>,
    replace: Option<&'a str>,
}

impl MintAt<'_> {
    /// Mint through a relay route or the iroh endpoint and stop there, or go
    /// on to a listener mint with whether it enrolls. A server whose only
    /// door is its iroh endpoint mints for it.
    fn mint_elsewhere(&self, door: Door) -> ControlFlow<ExitCode, bool> {
        let Self {
            socket,
            tokens,
            host,
            output,
            replace,
        } = *self;
        let door = match door {
            Door::Listener { enroll }
                if host.is_none() && super::iroh_door::only_iroh_bound(socket) =>
            {
                Door::Iroh { enroll }
            }
            door => door,
        };
        match door {
            Door::Listener { enroll } => ControlFlow::Continue(enroll),
            Door::Relay { route, enroll } => {
                let enroll = phone_enrollment_requested(enroll, output, true);
                ControlFlow::Break(mint_relay_link(
                    &route, socket, tokens, output, replace, enroll,
                ))
            }
            Door::Iroh { enroll } => {
                let enroll = phone_enrollment_requested(enroll, output, true);
                ControlFlow::Break(super::iroh_door::mint_iroh_link(
                    socket, tokens, output, replace, enroll,
                ))
            }
        }
    }
}

/// Mint the ticket before touching the credential store. A failed ticket write
/// must not leave a live bearer or revoke the predecessor of `replace_token`.
/// If credential mint fails, withdraw the unexposed ticket best-effort.
pub(super) fn mint_pairing_bundle(
    tokens: &Path,
    replace_token: Option<&str>,
    output: LinkOutput<'_>,
    enroll: bool,
) -> Option<(
    phux_server::auth::MintedCredential,
    Option<phux_server::workload::tickets::MintedTicket>,
)> {
    use phux_server::workload::{WorkloadPaths, tickets};
    let ticket = match output.guest {
        Some(whom) => match super::guest::mint(whom, tokens, output.expires_at) {
            Ok(ticket) => Some(ticket),
            Err(why) => {
                error!("pair: {why}");
                return None;
            }
        },
        None if enroll => Some(mint_enrollment_ticket()?),
        None => None,
    };
    let Some(credential) = mint_pairing_credential(tokens, replace_token, output) else {
        if let Some(ticket) = ticket.as_ref() {
            let registry = WorkloadPaths::from_env().registry;
            let withdrawn = if output.guest.is_some() {
                tickets::end_guest(&registry, tokens, &ticket.id)
            } else {
                tickets::revoke_ticket(&tickets::tickets_path(&registry), &ticket.id)
            };
            if let Err(err) = withdrawn {
                warn!("pair: could not withdraw unused enrollment ticket: {err}");
            }
        }
        return None;
    };
    if let Some(ticket) = ticket.as_ref().filter(|_| output.guest.is_some())
        && let Err(err) = super::guest::came_with(ticket, &credential.id)
    {
        // It only says which token to revoke with it, and that one opens nothing alone.
        warn!("pair: the list of guests does not name the token of this link: {err}");
    }
    // `--confirm`: neither is shown yet, so holding them now leaves no
    // window in which the link pairs unapproved.
    if output.confirm {
        let held = ticket
            .as_ref()
            .ok_or_else(|| "--confirm needs the link to carry an enrollment ticket".to_owned())
            .and_then(|ticket| super::confirm::hold(tokens, &ticket.id, &credential.id));
        if let Err(err) = held {
            error!("pair: could not hold the link for confirmation: {err}");
            let _ = phux_server::auth::revoke_credential(tokens, &credential.id);
            return None;
        }
    }
    if output.json && ticket.is_none() && !output.no_enroll && certificate_demanded() {
        warn!(
            "pair: only a device that is already enrolled can connect with this link: it carries \
             no enrollment ticket, and [policy] mode is \"paired\"; for a new device, mint it with \
             `phux pair --json --enroll`"
        );
    }
    Some((credential, ticket))
}

/// Whether the config admits a remote device only with an enrolled
/// certificate. `tailnet-owner` lets the owner's own devices in without one.
fn certificate_demanded() -> bool {
    phux_config::loader::load().is_ok_and(|config| {
        config.policy.mode == Some(phux_config::PolicyMode::Paired) && !config.policy.tailnet_owner
    })
}
