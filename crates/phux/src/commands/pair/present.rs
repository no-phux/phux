//! How a new credential is shown: on the terminal, in a file or as JSON.

use std::net::IpAddr;
use std::path::Path;
use std::process::ExitCode;

use super::addresses::PairAddresses;
use super::card::{HumanSecret, finish_human_mint, listener_pins};
use super::identity::{
    CertificatePaths, read_pairing_authority, read_pairing_fingerprint, warn_on_uncovered_names,
};
use super::link::{ServerPins, build_connect_link_pinned};
use super::link_name::link_name;
use super::{LiveListeners, guest};

/// How a mint presents its link.
#[derive(Debug, Clone, Copy)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one independent CLI flag per bool"
)]
pub(super) struct LinkOutput<'a> {
    /// The label the link carries.
    pub(super) name: Option<&'a str>,
    /// Render the link as a camera QR and hide the bearer text.
    pub(super) qr: bool,
    /// Render the QR beneath the printed link ([`shows_default_qr`]).
    pub(super) default_qr: bool,
    /// One JSON document on stdout instead of prose.
    pub(super) json: bool,
    /// Off-camera file that receives the bearer. Never printed.
    pub(super) secret_file: Option<&'a Path>,
    /// Absolute credential expiry, when `--expires` was set.
    pub(super) expires_at: Option<jiff::Timestamp>,
    /// The duration the operator typed (`15m`), for the expiry line.
    pub(super) expires_label: Option<&'a str>,
    /// Single-use link: unused by then, the bearer stops working.
    pub(super) first_use_by: Option<jiff::Timestamp>,
    /// `--no-enroll`.
    pub(super) no_enroll: bool,
    /// `--confirm`: hold the claim until the person approves its code.
    pub(super) confirm: bool,
    /// `--only`: who is invited, and to which block.
    pub(super) guest: Option<&'a guest::Whom>,
}

/// Print or file a listener mint. `--json` is the only path that writes the
/// bearer to stdout; camera and secret-file mints keep it out of the text.
pub(super) fn present_listener_credential(
    minted: &phux_server::auth::MintedCredential,
    ticket: Option<&phux_server::workload::tickets::MintedTicket>,
    tokens: &Path,
    certificate: &CertificatePaths,
    addresses: &PairAddresses,
    output: LinkOutput<'_>,
) -> ExitCode {
    let token = minted.secret();
    let fingerprint = read_pairing_fingerprint(&certificate.cert);
    let authority = read_pairing_authority(&certificate.cert);
    let checked = addresses.checked_names();
    warn_on_uncovered_names(&certificate.cert, &certificate.key, &checked);

    // The one-tap link (and its QR form) carries the token: it is the
    // secret, shown once on this terminal.
    let host_name = link_name(output.name, addresses.magic_dns_name.as_deref());
    let pins = ServerPins {
        leaf: fingerprint.as_deref(),
        authority: authority.as_deref(),
        enrollment: ticket.as_ref().map(|ticket| ticket.secret_hex.as_str()),
    };
    let link = addresses.server_url.as_deref().map(|url| {
        build_connect_link_pinned(
            url,
            addresses.quic_endpoint.as_deref(),
            Some(&host_name),
            pins,
            token,
        )
    });

    let expires_text = output.expires_at.map(format_rfc3339);
    if output.json {
        let mut document = pair_document(
            token,
            fingerprint.as_deref(),
            &addresses.overlay,
            &addresses.live,
            link.as_deref(),
            tokens,
            &minted.id,
            minted.generation,
            expires_text.as_deref(),
        );
        add_pins_to_document(&mut document, authority.as_deref(), ticket, output);
        return crate::output::json(&document);
    }

    let mut secret = HumanSecret::new(&minted.id, token, output);
    secret.fingerprint = fingerprint.as_deref();
    secret.link = link.as_deref();
    secret.host_name = &host_name;
    secret.ticket = ticket;
    secret.pins = listener_pins(
        fingerprint.as_deref(),
        authority.as_deref(),
        &addresses.overlay,
    );
    finish_human_mint(&secret, tokens)
}

/// The `phux pair --json` document. Pure, so the shape (including
/// `schema_version`) is unit-testable without touching the environment.
/// `ws_addr`/`quic_addr` are the listeners the running server reports bound,
/// null when that transport is not listening, which is what makes
/// `phux host add` fall back to `ssh://`.
#[allow(
    clippy::too_many_arguments,
    reason = "one field per documented key; a struct would only move the same names one level up"
)]
pub(super) fn pair_document(
    token: &str,
    fingerprint: Option<&str>,
    overlay: &[IpAddr],
    live: &LiveListeners,
    connect_link: Option<&str>,
    tokens_path: &std::path::Path,
    credential_id: &str,
    generation: u64,
    expires_at: Option<&str>,
) -> serde_json::Value {
    serde_json::json!({
        "schema_version": 1,
        "token": token,
        "cert_fingerprint": fingerprint,
        "overlay_addresses": overlay
            .iter()
            .map(std::string::ToString::to_string)
            .collect::<Vec<_>>(),
        "ws_addr": live.wss,
        "quic_addr": live.quic,
        "connect_link": connect_link,
        "tokens_path": tokens_path.display().to_string(),
        "credential_id": credential_id,
        "generation": generation,
        "expires_at": expires_at,
    })
}

/// The fields a mint document gained after its first schema: the CA pin,
/// an enrollment ticket, and the single-use link
/// deadline (#2398). Additive: `phux host add` reads them, and older readers
/// ignore them.
pub(super) fn add_pins_to_document(
    document: &mut serde_json::Value,
    authority: Option<&str>,
    ticket: Option<&phux_server::workload::tickets::MintedTicket>,
    output: LinkOutput<'_>,
) {
    document["ca_fingerprint"] = serde_json::json!(authority);
    document["single_use"] = serde_json::json!(output.first_use_by.is_some());
    document["link_expires_at"] = serde_json::json!(output.first_use_by.map(format_rfc3339));
    if let Some(ticket) = ticket {
        document["enrollment_ticket"] = serde_json::json!(ticket.secret_hex);
        document["enrollment_ticket_id"] = serde_json::json!(ticket.id);
        document["enrollment_expires_at"] = serde_json::json!(ticket.expires_at);
    }
    if let Some(whom) = output.guest {
        document["only"] = guest::document(whom);
    }
}

/// Whether a mint prints the QR beneath its text link by default: on a
/// terminal, unless the operator chose another form (`--qr` is the camera
/// form, `--no-qr` opts out, `--json` and `--secret-file` keep the bearer
/// off the screen). Piped output stays plain text a script can read.
pub(super) const fn shows_default_qr(other_form: bool, stdout_is_terminal: bool) -> bool {
    !other_form && stdout_is_terminal
}

/// A server with a remote listener is in `paired` mode and admits only
/// enrolled devices, so every link a human mint prints, QR or not, lets a
/// phone enroll (#2397). `--json` enrolls only on `--enroll`; `--no-enroll`
/// opts out of all of it.
pub(super) const fn phone_enrollment_requested(
    enroll: bool,
    output: LinkOutput<'_>,
    has_link: bool,
) -> bool {
    !output.no_enroll && (enroll || output.qr || (!output.json && has_link))
}

/// Where a human mint puts the bearer. JSON is a separate path and always
/// prints it, for `phux host add`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SecretSurface {
    /// Print the bearer and the connect link.
    Text,
    /// The bearer is only inside the QR.
    Qr,
    /// The bearer is only in the secret file.
    File,
    /// The bearer is in the QR and the secret file, never as text.
    QrAndFile,
}

pub(super) const fn secret_surface(output: LinkOutput<'_>) -> SecretSurface {
    match (output.qr, output.secret_file.is_some()) {
        (true, true) => SecretSurface::QrAndFile,
        (true, false) => SecretSurface::Qr,
        (false, true) => SecretSurface::File,
        (false, false) => SecretSurface::Text,
    }
}

/// Camera QR and `--secret-file` keep the bearer off stdout. `--json` does not.
pub(super) const fn hides_bearer(qr: bool, secret_file: bool, json: bool) -> bool {
    !json && (qr || secret_file)
}

/// Refuse to clobber or invent a parent for a pairing secret, before minting.
pub(super) fn prepare_secret_file(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() || path.file_name().is_none_or(std::ffi::OsStr::is_empty) {
        return Err("--secret-file needs a file path".to_owned());
    }
    if path.exists() {
        return Err(format!(
            "{} already exists; refuse to overwrite a pairing secret",
            path.display()
        ));
    }
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty());
    if let Some(parent) = parent
        && !parent.is_dir()
    {
        return Err(format!(
            "--secret-file parent {} is not a directory",
            parent.display()
        ));
    }
    Ok(())
}

pub(super) fn format_rfc3339(stamp: jiff::Timestamp) -> String {
    format!("{stamp:.0}")
}
