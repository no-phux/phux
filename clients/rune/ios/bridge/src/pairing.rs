//! Phone trust requirements layered on the shared dialer's transport policy.
use std::sync::Arc;

use phux_client_runtime::enroll::{DeviceSigner, held_identity};
use phux_client_runtime::{Target, TlsClientIdentity, Transport};
use serde::Deserialize;

mod endpoint;
mod invite;
use endpoint::{
    compact_pin, endpoint_target, is_hex_secret, is_loopback, parse_endpoint, validate_pin,
};
pub(super) use invite::parse_pairing_invite;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Configuration {
    endpoint: String,
    /// What the person calls this computer, from pairing. Only words: the
    /// endpoint is what gets dialed.
    name: Option<String>,
    // Accept the native app's metadata without carrying it into the dial.
    #[serde(rename = "app")]
    _app: Option<String>,
    #[serde(rename = "device")]
    _device: Option<String>,
    /// Relay SNI; also scopes the end-to-end authority handshake to its route.
    tls_server_name: Option<String>,
    certificate_pin: Option<String>,
    pub(super) token: Option<String>,
    #[serde(rename = "session")]
    _session: Option<String>,
    #[serde(default, rename = "resume")]
    _resume: bool,
    authority_ca: Option<String>,
    chain_pem: Option<String>,
    /// Public Keychain tag identifying the key this chain was issued to.
    key_id: Option<String>,
}

impl Configuration {
    /// Never learn trust from a connection. Off loopback, a host needs a
    /// pin and token supplied by pairing, just like the shared dialer.
    fn target(&self) -> Result<(Target, bool), String> {
        let url = parse_endpoint(&self.endpoint)?;
        let loopback = is_loopback(&url)?;
        let mut target = endpoint_target(&url)?;
        target.cert_fingerprint = self.certificate_pin.as_deref().map(compact_pin);
        target.token.clone_from(&self.token);
        target.authority.ca = self.authority_ca.as_deref().map(|pin| {
            format!(
                "sha256:{}",
                compact_pin(pin.strip_prefix("sha256:").unwrap_or(pin))
            )
        });
        self.validate_credential_shapes()?;
        self.apply_relay_route(&mut target)?;
        Self::require_native_trust(&mut target, loopback)?;
        self.require_phone_pairing(loopback, &target.transport)?;
        if let Some(name) = self.display_name() {
            name.clone_into(&mut target.name);
        }
        Ok((target, loopback))
    }

    /// The computer's name when pairing gave one fit to show.
    fn display_name(&self) -> Option<&str> {
        let name = self.name.as_deref()?.trim();
        (!name.is_empty() && !name.chars().any(char::is_control)).then_some(name)
    }

    fn apply_relay_route(&self, target: &mut Target) -> Result<(), String> {
        let Some(name) = &self.tls_server_name else {
            return Ok(());
        };
        if matches!(target.transport, Transport::Iroh(_)) {
            return Err(
                "An iroh:// endpoint is dialed by its key; it takes no relay route.".into(),
            );
        }
        let route = phux_client_runtime::target::validate_tls_server_name(name)
            .map_err(|_| "The relay route must be a DNS server name.")?;
        target.tls_server_name = Some(route.clone());
        target.authority.route = Some(route);
        Ok(())
    }

    pub fn enrollment_target(&self) -> Result<Target, String> {
        let (target, _) = self.target()?;
        if !matches!(target.transport, Transport::Quic(_) | Transport::Iroh(_)) {
            return Err("Enrollment needs a quic:// or iroh:// endpoint.".into());
        }
        if self.authority_ca.as_deref().is_none_or(str::is_empty) {
            return Err("Enrollment needs the certificate authority pin from pairing.".into());
        }
        Ok(target)
    }

    /// Validate before saving. Parsing the stored PEM and attaching the held
    /// signer happens in `target_with_identity`, before any connection starts.
    pub fn validate_connection(&self) -> Result<Target, String> {
        let (target, loopback) = self.target()?;
        if !loopback && self.chain_pem.as_deref().is_none_or(str::is_empty) {
            return Err("Enroll this phone before connecting to a remote host.".into());
        }
        if self.chain_pem.is_some() && self.key_id.as_deref().is_none_or(str::is_empty) {
            return Err("The enrolled device key is missing. Enroll this phone again.".into());
        }
        Ok(target)
    }

    pub fn target_with_identity(
        &self,
        signer: Option<Arc<dyn DeviceSigner>>,
    ) -> Result<Target, String> {
        let mut target = self.validate_connection()?;
        if let Some(chain) = &self.chain_pem {
            let signer = signer.ok_or("The platform-held device key is unavailable.")?;
            target.client_identity = TlsClientIdentity::Held(held_identity(chain, signer)?);
        }
        Ok(target)
    }

    fn validate_credential_shapes(&self) -> Result<(), String> {
        if let Some(pin) = &self.certificate_pin {
            validate_pin(pin)?;
        }
        if let Some(pin) = &self.authority_ca {
            validate_pin(pin.strip_prefix("sha256:").unwrap_or(pin))?;
        }
        if let Some(token) = self.token.as_deref()
            && !is_hex_secret(token)
        {
            return Err("The pairing token must contain 64 hexadecimal digits.".into());
        }
        Ok(())
    }

    /// Phone pairing additionally requires the original leaf and token even
    /// for QUIC/CA-only trust. An iroh endpoint has no leaf: its key and the
    /// pinned CA stand in. Enrollment and the held device key remain
    /// separate platform requirements, not native transport policy.
    fn require_phone_pairing(&self, loopback: bool, transport: &Transport) -> Result<(), String> {
        if loopback {
            return Ok(());
        }
        let leafless = matches!(transport, Transport::Iroh(_));
        let no_token = self.token.as_deref().is_none_or(str::is_empty);
        if leafless && no_token {
            return Err("A remote host needs its pairing token.".into());
        }
        if !leafless && (no_token || self.certificate_pin.as_deref().is_none_or(str::is_empty)) {
            return Err("A remote host needs its pairing certificate pin and token.".into());
        }
        Ok(())
    }

    fn require_native_trust(target: &mut Target, loopback: bool) -> Result<(), String> {
        use phux_client_runtime::dial::{CertTrust, InnerTls, PlanRefusal, WsTarget};
        let route = target.authority.route.as_deref();
        let trust = target.authority.trust(target.cert_fingerprint.as_deref());
        let verdict = match &target.transport {
            Transport::Quic(_) => CertTrust::for_endpoint(trust, loopback).and_then(|_| {
                InnerTls::for_route(
                    route,
                    target.authority.ca.as_deref(),
                    TlsClientIdentity::None,
                )
                .map(|_| ())
            }),
            Transport::Ws(url) => {
                let parsed = WsTarget::parse(url).map_err(|err| err.to_string())?;
                parsed
                    .credentials(trust, target.token.take(), route)
                    .map(|(_, token)| {
                        target.token = token;
                    })
            }
            Transport::Iroh(_) => target
                .authority
                .ca
                .as_ref()
                .map(|_| ())
                .ok_or(PlanRefusal::UnpinnedIroh),
            _ => unreachable!("endpoint_target admits only native QUIC, WebSocket and iroh"),
        };
        verdict.map_err(|error| match error {
            PlanRefusal::Unpinned | PlanRefusal::NoToken => {
                "A remote host needs its pairing certificate pin and token.".into()
            }
            PlanRefusal::Plaintext => {
                "Use quic:// or wss://; plaintext ws:// is allowed only on loopback.".into()
            }
            PlanRefusal::BadToken => "The pairing token must contain 64 hexadecimal digits.".into(),
            PlanRefusal::UnpinnedRelay => {
                "A relay route needs the server's certificate authority pin from pairing.".into()
            }
            PlanRefusal::RelayRequiresQuic => "A relay route needs a quic:// endpoint.".into(),
            PlanRefusal::UnpinnedIroh => {
                "An iroh:// endpoint needs the server's certificate authority pin from pairing."
                    .into()
            }
            PlanRefusal::BadEndpointId => {
                "An iroh:// endpoint names the server's key: 64 hexadecimal digits.".into()
            }
        })
    }
}
