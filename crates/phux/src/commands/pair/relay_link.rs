//! A link through a relay, which the server's own connector waits at.

use std::path::Path;
use std::process::ExitCode;

use super::card::{HumanSecret, finish_human_mint, relay_pins};
use super::connector::relay_connector;
use super::identity::resolve_certificate_paths;
use super::link::{ServerPins, build_relay_connect_link};
use super::link_name::link_name;
use super::mint::mint_pairing_bundle;
use super::present::{LinkOutput, add_pins_to_document, format_rfc3339, pair_document};
use super::{LiveListeners, RelayRoute, no_live_server};

/// Mint a credential that reaches this server through a relay route, and
/// print the relay link. The door is the server's outbound
/// connector, not a listener, so the ADR-0141 gate becomes: the server
/// answers on `socket`, and the config names the `[[connector]]` relay the
/// link dials. The link pins the relay's certificate (the relay terminates
/// only the outer TLS) and carries the route as `sni`, and pins this server's
/// CA as `ca`: the device runs its session end to end with this server, and
/// the token crosses the relay inside it.
pub(super) fn mint_relay_link(
    relay: &RelayRoute,
    socket: &Path,
    tokens: &Path,
    output: LinkOutput<'_>,
    replace_token: Option<&str>,
    enroll: bool,
) -> ExitCode {
    let connector = match relay_connector(relay).and_then(|connector| {
        server_answers(socket)?;
        Ok(connector)
    }) {
        Ok(connector) => connector,
        Err(refusal) => {
            error!("pair: {refusal}");
            return ExitCode::FAILURE;
        }
    };
    // The server's own CA, which a consumer verifies end to end through the
    // relay. A relayed consumer is admitted only through that
    // session, so a server whose certificate predates its CA has nothing to
    // pair through a relay: the plain relayed stream is retired.
    // Refused before anything is minted.
    let Some(authority) =
        phux_server::transport::tls::presented_authority(&resolve_certificate_paths(None).cert)
            .ok()
            .flatten()
    else {
        error!(
            "pair: pairing through a relay needs the server's certificate to chain to its \
             workload CA (ADR-0153); this one predates it. `phux workload authority --rotate` \
             issues one (every device then re-pairs)"
        );
        return ExitCode::FAILURE;
    };
    let Some((minted, ticket)) = mint_pairing_bundle(tokens, replace_token, output, enroll) else {
        return ExitCode::FAILURE;
    };
    let token = minted.secret().to_owned();
    let fingerprint = connector.cert_fingerprint.as_deref();
    let host_name = link_name(output.name, None);
    let pins = ServerPins {
        leaf: fingerprint,
        authority: Some(authority.as_str()),
        enrollment: ticket.as_ref().map(|ticket| ticket.secret_hex.as_str()),
    };
    let link = build_relay_connect_link(
        &connector.relay,
        &relay.route,
        Some(&host_name),
        pins,
        &token,
    );
    let expires_text = output.expires_at.map(format_rfc3339);
    if output.json {
        let mut doc = pair_document(
            &token,
            fingerprint,
            &[],
            &LiveListeners::default(),
            Some(&link),
            tokens,
            &minted.id,
            minted.generation,
            expires_text.as_deref(),
        );
        doc["relay"] = serde_json::json!({
            "endpoint": connector.relay,
            "route": relay.route,
        });
        add_pins_to_document(&mut doc, Some(authority.as_str()), ticket.as_ref(), output);
        return crate::output::json(&doc);
    }
    let mut secret = HumanSecret::new(&minted.id, &token, output);
    secret.fingerprint = fingerprint;
    secret.link = Some(&link);
    secret.host_name = &host_name;
    secret.ticket = ticket.as_ref();
    secret.pins = relay_pins(&connector.relay, &relay.route, fingerprint, &authority);
    finish_human_mint(&secret, tokens)
}

/// Ask the server on `socket` something, only to learn that it answers:
/// a relay link minted for a server that is not running reaches nothing.
pub(super) fn server_answers(socket: &Path) -> Result<(), String> {
    let runtime = crate::commands::build_cli_runtime()
        .map_err(|err| format!("could not build a runtime to ask the server: {err}"))?;
    runtime
        .block_on(crate::commands::listening::listening(socket))
        .map(|_| ())
        .map_err(|err| no_live_server(socket, &err))
}
