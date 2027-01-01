//! Registration and optional workload enrollment from a pasted connect code.
//!
//! `phux attach --remote NAME --code LINK` registers even when the link's
//! enrollment ticket does not redeem, and says so; `phux host add NAME --code
//! LINK` (what the desktop app runs for a link it is handed) refuses instead, so a
//! spent or expired link never leaves a host that cannot be dialed.

use super::{RemoteEntry, RemoteTarget, find_entry};
use crate::commands::enroll::{self, CertificateStatus, ClientIdentityFiles};
use crate::commands::{pair, remote};

/// Register a host from a pasted connect link and return the entry to dial.
pub(super) fn register_from_code(target: &RemoteTarget, code: &str) -> Result<RemoteEntry, String> {
    let link = pair::parse_connect_link(code).map_err(|err| format!("--code: {err}"))?;
    let name = registered_name(target);
    let new = validated(&name, &link)?;
    // A failure is a warning, as for `host add` over ssh: the host is still
    // registered, though a `paired` server, the only kind with a remote
    // listener, admits no dial without a certificate.
    let identity = match redeem_ticket(&name, &link, false) {
        Ok(identity) => identity,
        Err(err) => {
            warn!(
                "{name}: could not enroll a workload certificate: {err}; \
                 a server in `paired` mode refuses this host until it does (mint a new link with \
                 `phux pair --enroll` there; if that is refused too, phux there may be too old \
                 to read this computer's key: update it first)"
            );
            None
        }
    };
    if let Some(files) = &identity {
        ok!(
            "{name}: enrolled a workload certificate ({})",
            files.credential_id.as_deref().unwrap_or("unknown id")
        );
    }
    let new = save(new, &link, identity.as_ref())?;
    ok!("paired {name} -> {} (from the connect code)", new.endpoint);
    hint!("next time, `phux --remote {name}` needs no code");
    Ok(registered_entry(target, &new))
}

/// Register a host from a connect link only once its enrollment ticket, when
/// it carries one, has redeemed. Narrates nothing: the caller reports.
pub fn pair_from_code(
    target: &RemoteTarget,
    code: &str,
    hardware_key: bool,
) -> Result<(RemoteEntry, CertificateStatus), String> {
    let linked = enroll_from_code(target, code, hardware_key)?;
    let recorded = remote::add_or_update(&linked.new).map_err(|err| format!("--code: {err}"));
    recorded.inspect_err(|_| linked.discard())?;
    linked.pin();
    Ok((registered_entry(target, &linked.new), linked.status))
}

/// What a link made of a computer: an entry that is not written yet, whose files
/// are there.
pub(crate) struct Linked {
    pub(crate) new: remote::NewRemote,
    pub(crate) status: CertificateStatus,
    link: pair::ConnectLink,
    identity: Option<ClientIdentityFiles>,
}

impl Linked {
    /// Who vouches for the server from now on.
    pub(crate) fn pin(&self) {
        pin(&self.new, &self.link);
    }

    pub(crate) fn ca_fingerprint(&self) -> Option<&str> {
        self.link.ca_fingerprint.as_deref()
    }

    /// Nothing names the identity this enrolled: it must not outlive the refusal.
    fn discard(&self) {
        if let Some(files) = &self.identity {
            files.discard_if_fresh();
        }
    }
}

/// Redeem the link's ticket, when it has one, and write the files of its entry.
pub(crate) fn enroll_from_code(
    target: &RemoteTarget,
    code: &str,
    hardware_key: bool,
) -> Result<Linked, String> {
    let link = pair::parse_connect_link(code).map_err(|err| format!("--code: {err}"))?;
    let name = registered_name(target);
    let new = validated(&name, &link)?;
    if cannot_enroll(&link, held_identity(&name).is_some()) {
        return Err(format!("--code: {RELAY_LINK_NEEDS_TICKET}"));
    }
    let identity = redeem_ticket(&name, &link, hardware_key).map_err(|err| {
        format!(
            "--code: could not enroll with the link's single-use ticket ({err}); \
             the link may have expired or been used already, the machine may be unreachable, or \
             phux there may be too old to read this computer's key: update it if a new link \
             is refused too"
        )
    })?;
    let status = if identity.is_some() {
        CertificateStatus::Enrolled
    } else {
        CertificateStatus::Skipped
    };
    let new = with_files(new, &link, identity.as_ref()).inspect_err(|_| {
        // Nothing names the identity this enrolled: it must not outlive the refusal.
        if let Some(files) = &identity {
            files.discard_if_fresh();
        }
    })?;
    Ok(Linked {
        new,
        status,
        link,
        identity,
    })
}

/// Why a relay link with no enrollment ticket registers nothing here.
pub(super) const RELAY_LINK_NEEDS_TICKET: &str = "this relay or iroh link carries no \
     enrollment ticket and this machine holds no client certificate for the server, which \
     admits such a device only with one (ADR-0179), so nothing was registered. On the server, \
     mint the link with `phux pair --relay-route ROUTE` or `phux pair --iroh` (its printed \
     link carries a ticket), or add `--enroll` to a `--json` mint";

/// A relay or iroh link a machine cannot use: it carries no ticket to enroll
/// a client certificate with, and none is held for the entry already. Both
/// reach a paired server only. A direct link says nothing of the server's
/// mode, so it is not judged here.
pub(super) const fn cannot_enroll(link: &pair::ConnectLink, holds_identity: bool) -> bool {
    (link.tls_server_name.is_some() || link.iroh.is_some())
        && link.enrollment_ticket.is_none()
        && !holds_identity
}

/// The client certificate and key the entry `name` already records: what a
/// link minted without a ticket (`phux pair --no-enroll`, for a device
/// already enrolled) keeps instead of dropping.
fn held_identity(name: &str) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    let entry = remote::find(name)?;
    entry.client_cert.zip(entry.client_key)
}

/// The entry the link describes, validated before anything is enrolled or
/// written: a rejected name or an unpinned routable endpoint must not leave
/// an orphaned bearer token or identity on disk. Same ordering `phux host
/// add` uses, and for the same reason.
fn validated(name: &str, link: &pair::ConnectLink) -> Result<remote::NewRemote, String> {
    let token_file = enroll::token_path(&phux_config::instance::state_dir(), name);
    // A relay link registers the relay with its route; any other
    // prefers its supplied WebSocket url, with its QUIC route kept beside it
    // for attach to promote once it answers. A QUIC-only code registers QUIC.
    let endpoint = link
        .registry_endpoint()
        .ok_or_else(|| "--code: the connect code names no endpoint".to_owned())?;
    let new = remote::NewRemote::new(
        name,
        endpoint,
        Some(&token_file),
        link.cert_fingerprint.as_deref(),
        None,
    )
    .and_then(|new| new.with_tls_server_name(link.tls_server_name.as_deref()))
    .and_then(|new| new.with_direct(link.quic.as_deref()))
    .map_err(|err| format!("--code: {err}"))?;
    // The ticket is single-use: a registry we cannot write must refuse now,
    // not after the server has enrolled a credential nothing will name.
    registry_writable().map_err(|err| format!("--code: {err}"))?;
    Ok(new)
}

/// Fail now if [`remote::add_or_update`] could not write the registry (a dev
/// build aimed at production state, a malformed or busy config).
fn registry_writable() -> Result<(), String> {
    crate::commands::toml_registry::edit_document(&phux_config::loader::config_path())?;
    remote::load_registry().map(drop)
}

/// Write the token and the entry, then pin the link's authority.
fn save(
    new: remote::NewRemote,
    link: &pair::ConnectLink,
    identity: Option<&ClientIdentityFiles>,
) -> Result<remote::NewRemote, String> {
    let new = with_files(new, link, identity)?;
    remote::add_or_update(&new).map_err(|err| format!("--code: {err}"))?;
    pin(&new, link);
    Ok(new)
}

/// Name the key in the entry and write its token.
fn with_files(
    new: remote::NewRemote,
    link: &pair::ConnectLink,
    identity: Option<&ClientIdentityFiles>,
) -> Result<remote::NewRemote, String> {
    // A ticketless link keeps the identity the entry already holds.
    let held = identity
        .is_none()
        .then(|| held_identity(&new.name))
        .flatten();
    let paths = identity
        .map(|files| (files.certificate.as_path(), files.private_key.as_path()))
        .or_else(|| {
            held.as_ref()
                .map(|(cert, key)| (cert.as_path(), key.as_path()))
        });
    let new = new
        .with_client_identity(paths)
        .map_err(|err| format!("--code: {err}"))?;
    let token_file = new
        .token_file
        .clone()
        .ok_or_else(|| "--code: the entry has no token file".to_owned())?;
    enroll::write_token(&token_file, &link.token).map_err(|err| format!("--code: {err}"))?;
    Ok(new)
}

fn pin(new: &remote::NewRemote, link: &pair::ConnectLink) {
    // A relay link pins the relay's leaf, and its `ca` is the server's,
    // which the end-to-end session inside the relayed stream verifies:
    // keyed by the route beside the relay's leaf. An iroh link has no
    // leaf: its `ca` is keyed by the endpoint id the iroh hop authenticates.
    let iroh_id = link
        .iroh
        .as_deref()
        .and_then(|endpoint| endpoint.strip_prefix(phux_client_runtime::target::IROH_SCHEME));
    remote::pin_authority(
        &new.name,
        iroh_id.or(link.cert_fingerprint.as_deref()),
        link.tls_server_name.as_deref(),
        link.ca_fingerprint.as_deref(),
    );
}

/// Enroll a workload certificate with the link's single-use ticket, when it
/// carries one. `Ok(None)` when it carries none.
fn redeem_ticket(
    name: &str,
    link: &pair::ConnectLink,
    hardware_key: bool,
) -> Result<Option<ClientIdentityFiles>, String> {
    let Some(ticket) = link.enrollment_ticket.as_deref() else {
        return Ok(None);
    };
    let endpoint = link
        .iroh
        .as_deref()
        .or_else(|| {
            link.quic
                .as_deref()
                .and_then(|quic| quic.strip_prefix("quic://"))
        })
        .ok_or_else(|| {
            "the link carries an enrollment ticket but no quic or iroh endpoint to enroll over"
                .to_owned()
        })?;
    let remotes_dir = phux_config::instance::state_dir().join("remotes");
    let pins = enroll::TicketPins {
        leaf: link.cert_fingerprint.as_deref(),
        authority: link.ca_fingerprint.as_deref(),
        route: link.tls_server_name.as_deref(),
    };
    // An entry already on a hardware key stays on one.
    let held = remote::find(name).and_then(|entry| entry.client_key);
    let workload = enroll::WorkloadEnrollment {
        dir: &remotes_dir,
        name,
        hardware_key: hardware_key || enroll::is_hardware_key(held.as_deref()),
    };
    enroll::enroll_with_ticket(endpoint, &pins, ticket, &workload).map(Some)
}

/// The typed name, or `NAME-PORT` beside another server's `NAME`.
fn registered_name(target: &RemoteTarget) -> String {
    super::registration_name(
        crate::commands::host::HostRole::Remote,
        &target.registry_name(),
        target.port,
    )
}

/// Read back the entry just registered, so a write that did not round-trip
/// fails here; falls back to the synthesized entry if the config is unreadable.
fn registered_entry(target: &RemoteTarget, new: &remote::NewRemote) -> RemoteEntry {
    find_entry(target).unwrap_or_else(|| RemoteEntry {
        index: 0,
        name: new.name.clone(),
        endpoint: new.endpoint.clone(),
        token_file: new.token_file.clone(),
        cert_fingerprint: new.cert_fingerprint.clone(),
        tls_server_name: new.tls_server_name.clone(),
        session: None,
        ssh: None,
        direct: new.direct.clone(),
        remote_phux: new.remote_phux.clone(),
        client_cert: new.client_cert.clone(),
        client_key: new.client_key.clone(),
        color: None,
        paused: false,
    })
}
