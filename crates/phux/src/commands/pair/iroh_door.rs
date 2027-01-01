//! `phux pair --iroh`: a link that dials this server's iroh endpoint by its
//! public key, hole-punched device to device, with n0's relays as the
//! fallback path (`docs/remote.md#direct-device-connections`).

use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use phux_protocol::wire::{RemoteListenerSlot, RemoteListenerTransport, RemoteListenersReport};

use super::card::Fact;
use super::card::{HumanSecret, finish_human_mint};
use super::identity::resolve_certificate_paths;
use super::link::{ServerPins, push_link_credentials};
use super::link_name::link_name;
use super::mint::mint_pairing_bundle;
use super::present::{LinkOutput, add_pins_to_document, format_rfc3339, pair_document};
use super::{LiveListeners, no_live_server, rebind_server};
use crate::commands::listening::listening;
use phux_client_runtime::pairing::CONNECT_URI_PREFIX;

/// How long a restarted server gets to report its iroh endpoint.
const IROH_WAIT: Duration = Duration::from_secs(15);
/// Cadence of that poll.
const IROH_POLL: Duration = Duration::from_millis(200);

/// Why a server certificate no workload CA issued cannot back an iroh link.
const PREDATES_AUTHORITY: &str = "an iroh link needs the server's certificate to chain to its \
     workload CA; this one predates it, so nothing was changed or minted. `phux workload \
     authority --rotate` issues one (every device then re-pairs)";

/// Mint a credential for the server's iroh endpoint and print its link.
/// With `[iroh]` off, `--iroh` is the opt-in: it turns it on (and paired
/// mode, when no mode is set) and restarts the server, panes kept.
pub(super) fn mint_iroh_link(
    socket: &Path,
    tokens: &Path,
    output: LinkOutput<'_>,
    replace_token: Option<&str>,
    enroll: bool,
) -> ExitCode {
    // The device verifies this server end to end inside the iroh
    // connection against its CA, as through a relay. A certificate that
    // predates the CA is refused before the config or the server changes;
    // one not issued yet is provisioned by the restart and checked after.
    let certificate = resolve_certificate_paths(None).cert;
    let authority = || {
        phux_server::transport::tls::presented_authority(&certificate)
            .ok()
            .flatten()
    };
    if certificate.exists() && authority().is_none() {
        error!("pair: {PREDATES_AUTHORITY}");
        return ExitCode::FAILURE;
    }
    let endpoint = match ensure_iroh_endpoint(socket) {
        Ok(endpoint) => endpoint,
        Err(refusal) => {
            error!("pair: {refusal}");
            return ExitCode::FAILURE;
        }
    };
    let Some(authority) = authority() else {
        error!("pair: {PREDATES_AUTHORITY}");
        return ExitCode::FAILURE;
    };
    let Some((minted, ticket)) = mint_pairing_bundle(tokens, replace_token, output, enroll) else {
        return ExitCode::FAILURE;
    };
    let token = minted.secret().to_owned();
    let host_name = link_name(output.name, None);
    let pins = ServerPins {
        leaf: None,
        authority: Some(authority.as_str()),
        enrollment: ticket.as_ref().map(|ticket| ticket.secret_hex.as_str()),
    };
    let link = build_iroh_connect_link(&endpoint, Some(&host_name), pins, &token);
    let expires_text = output.expires_at.map(format_rfc3339);
    if output.json {
        let mut doc = pair_document(
            &token,
            None,
            &[],
            &LiveListeners::default(),
            Some(&link),
            tokens,
            &minted.id,
            minted.generation,
            expires_text.as_deref(),
        );
        doc["iroh"] = serde_json::json!(endpoint);
        add_pins_to_document(&mut doc, Some(authority.as_str()), ticket.as_ref(), output);
        return crate::output::json(&doc);
    }
    let mut secret = HumanSecret::new(&minted.id, &token, output);
    secret.link = Some(&link);
    secret.host_name = &host_name;
    secret.ticket = ticket.as_ref();
    secret.pins = vec![
        Fact::new("Iroh", format!("{endpoint} (found by its public key)")),
        Fact::new(
            "Server CA",
            format!("{authority} (verified end to end inside the connection)"),
        ),
    ];
    finish_human_mint(&secret, tokens)
}

/// Build an iroh link: the endpoint, then the fields every link ends with.
pub(super) fn build_iroh_connect_link(
    endpoint: &str,
    name: Option<&str>,
    pins: ServerPins<'_>,
    token: &str,
) -> String {
    let mut link = format!("{CONNECT_URI_PREFIX}?iroh={endpoint}");
    push_link_credentials(&mut link, name, pins, token);
    link
}

/// The server's bound iroh endpoint, turning `[iroh]` on and restarting
/// the server first when it is off.
fn ensure_iroh_endpoint(socket: &Path) -> Result<String, String> {
    let runtime = crate::commands::build_cli_runtime()
        .map_err(|err| format!("could not build a runtime to ask the server: {err}"))?;
    if let Some(slot) = iroh_slot(&runtime, socket)? {
        return bound_endpoint(&slot);
    }
    let config = phux_config::loader::config_path();
    enable_iroh(&config)?;
    info!(
        "pair: set [iroh] enabled = true in {}; restarting the server (panes are kept)",
        config.display()
    );
    rebind_server(socket).map_err(|err| {
        format!("{err}; [iroh] is already on in config.toml, so `phux upgrade` binds it")
    })?;
    let deadline = Instant::now() + IROH_WAIT;
    loop {
        if let Ok(Some(slot)) = iroh_slot(&runtime, socket) {
            return bound_endpoint(&slot);
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "the server at {} did not report an iroh endpoint after the restart; \
                 `phux doctor` names why",
                socket.display()
            ));
        }
        std::thread::sleep(IROH_POLL);
    }
}

/// The server's iroh row, bound or not; `None` when it has none.
fn iroh_slot(
    runtime: &tokio::runtime::Runtime,
    socket: &Path,
) -> Result<Option<RemoteListenerSlot>, String> {
    let heard = runtime
        .block_on(listening(socket))
        .map_err(|err| no_live_server(socket, &err))?;
    Ok(heard.report.and_then(|report| {
        report
            .listeners
            .into_iter()
            .find(|slot| slot.transport == RemoteListenerTransport::Iroh)
    }))
}

/// Whether the server's iroh endpoint is its only door a device can dial:
/// the endpoint bound and no listener. A plain `phux pair` then mints for it
/// instead of refusing for want of an address, so a computer paired once
/// with `--iroh` keeps handing out iroh links.
pub(super) fn only_iroh_bound(socket: &Path) -> bool {
    let Ok(runtime) = crate::commands::build_cli_runtime() else {
        return false;
    };
    runtime
        .block_on(listening(socket))
        .ok()
        .and_then(|heard| heard.report)
        .is_some_and(|report| iroh_is_the_only_door(&report))
}

/// [`only_iroh_bound`] for one listener report. A relay connector is not a
/// door here: a link through it needs `--relay-route`.
fn iroh_is_the_only_door(report: &RemoteListenersReport) -> bool {
    let bound = report.listeners.iter().filter(|slot| slot.bound);
    let mut iroh = false;
    for slot in bound {
        match slot.transport {
            RemoteListenerTransport::Iroh => iroh = true,
            RemoteListenerTransport::Relay => {}
            _ => return false,
        }
    }
    iroh
}

/// A bound row's `iroh://ID`, or the reason it is not bound.
fn bound_endpoint(slot: &RemoteListenerSlot) -> Result<String, String> {
    match (&slot.addr, slot.bound) {
        (Some(endpoint), true) => Ok(endpoint.clone()),
        _ => Err(format!(
            "the server's iroh endpoint is {}, so none was minted (`phux doctor`)",
            slot.unbound_label()
        )),
    }
}

/// Write `[iroh] enabled = true`, and `[policy] mode = "paired"` when no
/// mode is set: a server admits a remote entry point only in paired mode.
fn enable_iroh(config: &Path) -> Result<(), String> {
    let mode = phux_config::loader::load_from(config)
        .map(|loaded| loaded.policy.mode)
        .map_err(|err| format!("{}: {err}; run `phux config check`", config.display()))?;
    match mode {
        Some(phux_config::PolicyMode::Local) => {
            return Err(format!(
                "{} sets [policy] mode = \"local\", which admits no remote device; set it to \
                 \"paired\" to pair over iroh",
                config.display()
            ));
        }
        None => super::write_paired_mode(config)?,
        Some(phux_config::PolicyMode::Paired) => {}
    }
    phux_config::settings::write_edit(
        config,
        "iroh.enabled",
        phux_config::settings::Edit::Set(toml::Value::Boolean(true)),
    )
    .map(|_| ())
    .map_err(|err| {
        format!(
            "could not set [iroh] enabled in {}: {err}",
            config.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::{ServerPins, build_iroh_connect_link, enable_iroh, iroh_is_the_only_door};
    use phux_protocol::wire::{
        ListenerDisabledReason, RemoteListenerSlot, RemoteListenerTransport, RemoteListenersReport,
    };

    #[test]
    fn a_plain_pair_falls_back_to_iroh_only_when_nothing_else_is_bound() {
        let report = |slots: Vec<RemoteListenerSlot>| {
            let mut report = RemoteListenersReport::new();
            report.listeners = slots;
            report
        };
        let iroh = || RemoteListenerSlot::bound(RemoteListenerTransport::Iroh, "iroh://ab");
        let unbound_quic = || {
            RemoteListenerSlot::disabled(
                RemoteListenerTransport::Quic,
                None,
                ListenerDisabledReason::PolicyModeRefused,
            )
        };
        assert!(iroh_is_the_only_door(&report(vec![iroh(), unbound_quic()])));
        assert!(iroh_is_the_only_door(&report(vec![
            iroh(),
            RemoteListenerSlot::bound(RemoteListenerTransport::Relay, "relay:1"),
        ])));
        assert!(!iroh_is_the_only_door(&report(vec![
            iroh(),
            RemoteListenerSlot::bound(RemoteListenerTransport::Quic, "100.64.0.2:8788"),
        ])));
        assert!(!iroh_is_the_only_door(&report(vec![unbound_quic()])));
        assert!(!iroh_is_the_only_door(&report(Vec::new())));
    }

    #[test]
    fn an_iroh_link_round_trips_through_the_parser() {
        let id = "c3".repeat(32);
        let endpoint = format!("iroh://{id}");
        let ca = format!("sha256:{}", "d4".repeat(32));
        let link = build_iroh_connect_link(
            &endpoint,
            Some("mini"),
            ServerPins {
                leaf: None,
                authority: Some(&ca),
                enrollment: Some("e5"),
            },
            "f6",
        );
        let parsed = phux_client_runtime::pairing::parse_connect_link(&link).expect("parses");
        assert_eq!(parsed.iroh.as_deref(), Some(endpoint.as_str()));
        assert_eq!(parsed.ca_fingerprint.as_deref(), Some(ca.as_str()));
        assert_eq!(parsed.enrollment_ticket.as_deref(), Some("e5"));
        assert_eq!(parsed.token, "f6");
        assert_eq!(parsed.name.as_deref(), Some("mini"));
    }

    #[test]
    fn enabling_iroh_keeps_the_config_and_refuses_local_mode() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = dir.path().join("config.toml");
        std::fs::write(&config, "# mine\n[policy]\nmode = \"paired\"\n").expect("write");
        enable_iroh(&config).expect("enable");
        let loaded = phux_config::loader::load_from(&config).expect("loads");
        assert!(loaded.iroh.enabled);
        assert!(
            std::fs::read_to_string(&config)
                .expect("read")
                .contains("# mine")
        );

        std::fs::write(&config, "[policy]\nmode = \"local\"\n").expect("write");
        assert!(enable_iroh(&config).is_err());
        let loaded = phux_config::loader::load_from(&config).expect("loads");
        assert!(!loaded.iroh.enabled);
    }
}
