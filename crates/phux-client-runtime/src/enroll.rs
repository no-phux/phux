//! Device enrollment for clients without ssh
//! (`docs/remote.md#pairing-with-a-link`).
//!
//! A key the platform keystore holds, a CSR it signs, the enrollment ALPN
//! exchange, and the identity every later dial presents. The private key never
//! crosses this boundary: a [`DeviceSigner`] exposes the public point and
//! signs.

use std::sync::Arc;

use phux_dial::enroll::{EnrollDial, check_issued_chain};
use phux_dial::{CertTrust, HeldIdentity};
use phux_protocol::enroll::Request;
use rustls::SignatureScheme;
use rustls::pki_types::CertificateDer;

use crate::connection::{Target, Transport};

/// What an enrollment error adds once its request may have gone out.
///
/// A refusal is an answer and does not carry it. The server spends the ticket
/// before it replies, so only an error without this phrase can leave a code
/// to try again.
pub const CODE_MAY_BE_USED: &str = "the pairing code may already be used";

mod diagnostics;
use diagnostics::EnrollmentTrace;

/// A P-256 key held where this process cannot read it (Secure Enclave,
/// `StrongBox`, a TPM).
pub trait DeviceSigner: Send + Sync {
    /// The uncompressed public point, X9.62 (`0x04 || X || Y`, 65 bytes).
    fn public_point(&self) -> Vec<u8>;
    /// ECDSA P-256 over SHA-256 of `message`, DER-encoded.
    ///
    /// # Errors
    ///
    /// Whatever the keystore reports, as text; it reaches the user.
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String>;
}

/// A device enrolled with a ticket.
#[derive(Debug, Clone)]
pub struct EnrolledDevice {
    /// The issued chain, PEM (public): store it beside the device key.
    pub chain_pem: String,
    /// What a dial presents from now on.
    pub identity: HeldIdentity,
}

/// The identity a stored chain and a device key present.
///
/// # Errors
///
/// A chain that does not parse.
pub fn held_identity(
    chain_pem: &str,
    signer: Arc<dyn DeviceSigner>,
) -> Result<HeldIdentity, String> {
    use rustls::pki_types::pem::PemObject;
    let chain = CertificateDer::pem_slice_iter(chain_pem.as_bytes())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "the stored certificate chain is not PEM".to_owned())?;
    if chain.is_empty() {
        return Err("the stored certificate chain is empty".to_owned());
    }
    Ok(HeldIdentity {
        chain,
        key: Arc::new(DeviceSigningKey(signer)),
    })
}

/// How an enrollment reaches the server, with the CA pinned at pairing.
enum EnrollRoute {
    /// The enrollment ALPN on a QUIC listener, or through a relay route.
    Quic(EnrollDial),
    /// The enrollment ALPN on the server's iroh endpoint.
    #[cfg(feature = "iroh")]
    Iroh(phux_dial::iroh::IrohDial),
}

/// Plan `target`'s enrollment route and name the CA its reply must chain to.
/// The CA is pinned at pairing (the link's `ca`); enrollment never learns it
/// from the reply.
async fn enroll_route(target: &Target) -> Result<(EnrollRoute, String), String> {
    let name = target.name.as_str();
    let unpinned = || {
        format!(
            "{name}: enrollment needs the server's certificate authority pinned (the link's \
             `ca`); pair again with a link `phux pair --enroll` printed"
        )
    };
    match &target.transport {
        Transport::Quic(authority) => {
            let resolved = target
                .resolved()
                .ok_or_else(|| format!("{name}: not a remote target"))?;
            let plan = crate::dial::plan_quic_with_token(&resolved, authority, None).await?;
            // The server's trust: inside the relayed session when there is one.
            let server_trust = plan
                .inner
                .as_ref()
                .map_or(&plan.trust, |inner| &inner.trust);
            let CertTrust::Authority { ca: pinned } = server_trust else {
                return Err(unpinned());
            };
            let pinned = pinned.clone();
            let dial = EnrollDial {
                addr: plan.addr,
                alternates: plan.alternates,
                server_name: plan.server_name,
                trust: plan.trust,
                inner: plan.inner,
            };
            Ok((EnrollRoute::Quic(dial), pinned))
        }
        #[cfg(feature = "iroh")]
        Transport::Iroh(id) => {
            let pinned = target.authority.ca.clone().ok_or_else(unpinned)?;
            // Enrollment presents no identity: the device has none yet.
            let dial = phux_dial::iroh::IrohDial::plan(
                id,
                None,
                Some(&pinned),
                phux_dial::TlsClientIdentity::None,
            )
            .map_err(|refusal| format!("{name}: {refusal}"))?;
            Ok((EnrollRoute::Iroh(dial), pinned))
        }
        _ => Err(format!(
            "{name}: enrollment needs a quic:// or iroh:// endpoint"
        )),
    }
}

/// Enroll the device key with `ticket_hex` over `target`'s QUIC or iroh
/// endpoint, trusting the server as a dial to `target` would, and check the
/// reply before returning it (`docs/remote.md#adding-a-machine`).
///
/// # Errors
///
/// A target that is neither QUIC nor iroh, a refused ticket, or a reply that
/// is lost or fails a check, which adds [`CODE_MAY_BE_USED`]; the wording
/// names the failure, never the ticket.
async fn enroll_target(
    target: &Target,
    ticket_hex: &str,
    signer: Arc<dyn DeviceSigner>,
    trace: &EnrollmentTrace,
) -> Result<EnrolledDevice, String> {
    let name = target.name.as_str();
    trace.record("enroll_validate");
    let ticket = parse_ticket(ticket_hex)?;
    trace.record("enroll_plan");
    let (route, pinned) = enroll_route(target).await?;
    trace.record("enroll_public_key");
    let key = DeviceKeyData::of(signer.as_ref())?;
    trace.record("enroll_csr");
    let csr = device_csr(&key, Arc::clone(&signer))?;
    let request = Request { ticket, csr };
    let chain_pem = match &route {
        EnrollRoute::Quic(dial) => trace.exchange(name, dial, &request).await?,
        #[cfg(feature = "iroh")]
        EnrollRoute::Iroh(dial) => Box::pin(trace.exchange_iroh(name, dial, &request)).await?,
    };
    trace.record("enroll_chain");
    let spki = rcgen::PublicKeyData::subject_public_key_info(&key);
    let chain = check_issued_chain(&chain_pem, &spki, Some(pinned.as_str())).map_err(|reason| {
        format!("{name}: the issued certificate was refused: {reason}; {CODE_MAY_BE_USED}")
    })?;
    Ok(EnrolledDevice {
        identity: HeldIdentity {
            chain,
            key: Arc::new(DeviceSigningKey(signer)),
        },
        chain_pem,
    })
}

/// `enroll_target` on a runtime of its own, for a binding calling from a
/// thread it owns.
///
/// Reaching the server has the usual dial timeout and a sent request's reply
/// a longer one; local preparation and runtime construction are outside both.
///
/// # Errors
///
/// As `enroll_target`, or no runtime.
pub fn enroll_target_blocking(
    target: &Target,
    ticket_hex: &str,
    signer: Arc<dyn DeviceSigner>,
) -> Result<EnrolledDevice, String> {
    let trace = EnrollmentTrace::new();
    trace.record("enroll_runtime");
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|err| {
            trace.finish(false);
            format!("enrollment runtime: {err}")
        })?
        .block_on(enroll_target(target, ticket_hex, signer, &trace));
    trace.finish(result.is_ok());
    result
}

/// The six-digit code to show while [`enroll_target_blocking`] runs.
///
/// `docs/remote.md#confirming-a-pairing`: a server paired with
/// `phux pair --confirm` shows the same code and holds the enrollment until
/// the person there approves it.
///
/// # Errors
///
/// A ticket that is not 64 hex digits, or a key that is not P-256.
pub fn pairing_code(ticket_hex: &str, signer: &dyn DeviceSigner) -> Result<String, String> {
    let ticket = parse_ticket(ticket_hex)?;
    let key = DeviceKeyData::of(signer)?;
    let spki = rcgen::PublicKeyData::subject_public_key_info(&key);
    Ok(phux_dial::enroll::pairing_code(&ticket, &spki))
}

fn parse_ticket(ticket_hex: &str) -> Result<Vec<u8>, String> {
    let ticket = ticket_hex.trim();
    let bytes = (ticket.len() == 64 && ticket.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| {
            (0..32)
                .map(|index| u8::from_str_radix(&ticket[index * 2..index * 2 + 2], 16))
                .collect::<Result<Vec<u8>, _>>()
                .ok()
        })
        .flatten();
    bytes.ok_or_else(|| "the enrollment ticket is not 64 hex digits".to_owned())
}

/// A certificate signing request for `signer`'s key, signed by it, PEM.
///
/// # Errors
///
/// A key that is not an uncompressed P-256 point, or a signer that refused.
#[cfg(target_os = "macos")]
pub(crate) fn signed_csr_pem(signer: &Arc<dyn DeviceSigner>) -> Result<String, String> {
    device_request(&DeviceKeyData::of(signer.as_ref())?, Arc::clone(signer))?
        .pem()
        .map_err(|err| format!("encode the enrollment request: {err}"))
}

/// The device's public key as rcgen sees it, and a signer it can call.
struct DeviceKeyData {
    point: Vec<u8>,
}

impl DeviceKeyData {
    fn of(signer: &dyn DeviceSigner) -> Result<Self, String> {
        let point = signer.public_point();
        if point.len() != 65 || point[0] != 0x04 {
            return Err("the device key is not an uncompressed P-256 point".to_owned());
        }
        Ok(Self { point })
    }
}

impl rcgen::PublicKeyData for DeviceKeyData {
    fn der_bytes(&self) -> &[u8] {
        &self.point
    }

    fn algorithm(&self) -> &'static rcgen::SignatureAlgorithm {
        &rcgen::PKCS_ECDSA_P256_SHA256
    }
}

struct CsrSigner<'a> {
    key: &'a DeviceKeyData,
    signer: Arc<dyn DeviceSigner>,
}

impl rcgen::PublicKeyData for CsrSigner<'_> {
    fn der_bytes(&self) -> &[u8] {
        &self.key.point
    }

    fn algorithm(&self) -> &'static rcgen::SignatureAlgorithm {
        &rcgen::PKCS_ECDSA_P256_SHA256
    }
}

impl rcgen::SigningKey for CsrSigner<'_> {
    fn sign(&self, msg: &[u8]) -> Result<Vec<u8>, rcgen::Error> {
        self.signer
            .sign(msg)
            .map_err(|_| rcgen::Error::RemoteKeyError)
    }
}

/// A CSR for the device key, signed by it. The authority takes only the
/// public key from it, so its subject is a placeholder.
fn device_csr(key: &DeviceKeyData, signer: Arc<dyn DeviceSigner>) -> Result<Vec<u8>, String> {
    device_request(key, signer).map(|request| request.der().to_vec())
}

fn device_request(
    key: &DeviceKeyData,
    signer: Arc<dyn DeviceSigner>,
) -> Result<rcgen::CertificateSigningRequest, String> {
    rcgen::CertificateParams::new(Vec::<String>::new())
        .map_err(|err| format!("build the enrollment request: {err}"))?
        .serialize_request(&CsrSigner { key, signer })
        .map_err(|err| format!("the device key could not sign the enrollment request: {err}"))
}

/// rustls's view of a device key: ECDSA P-256 with SHA-256 only, which is
/// what the keystores hold.
struct DeviceSigningKey(Arc<dyn DeviceSigner>);

impl std::fmt::Debug for DeviceSigningKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DeviceSigningKey(..)")
    }
}

impl rustls::sign::SigningKey for DeviceSigningKey {
    fn choose_scheme(&self, offered: &[SignatureScheme]) -> Option<Box<dyn rustls::sign::Signer>> {
        offered
            .contains(&SignatureScheme::ECDSA_NISTP256_SHA256)
            .then(|| {
                Box::new(DeviceTlsSigner(Arc::clone(&self.0))) as Box<dyn rustls::sign::Signer>
            })
    }

    fn algorithm(&self) -> rustls::SignatureAlgorithm {
        rustls::SignatureAlgorithm::ECDSA
    }
}

struct DeviceTlsSigner(Arc<dyn DeviceSigner>);

impl std::fmt::Debug for DeviceTlsSigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DeviceTlsSigner(..)")
    }
}

impl rustls::sign::Signer for DeviceTlsSigner {
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, rustls::Error> {
        crate::connection::trace::phase("tls_sign_started");
        let result = self.0.sign(message);
        crate::connection::trace::phase("tls_sign_returned");
        result.map_err(|reason| rustls::Error::General(format!("device key: {reason}")))
    }

    fn scheme(&self) -> SignatureScheme {
        SignatureScheme::ECDSA_NISTP256_SHA256
    }
}

/// A software P-256 key behind the [`DeviceSigner`] seam, for tests and for
/// embedders with no keystore. The key lives in this process.
#[cfg(test)]
pub struct SoftwareSigner(rcgen::KeyPair);

#[cfg(test)]
impl std::fmt::Debug for SoftwareSigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SoftwareSigner(..)")
    }
}

#[cfg(test)]
impl SoftwareSigner {
    /// A fresh key.
    ///
    /// # Panics
    ///
    /// When the platform has no randomness.
    #[must_use]
    #[allow(clippy::expect_used, reason = "test fixture")]
    pub fn generate() -> Self {
        Self(rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("P-256 key"))
    }
}

#[cfg(test)]
impl DeviceSigner for SoftwareSigner {
    fn public_point(&self) -> Vec<u8> {
        rcgen::PublicKeyData::der_bytes(&self.0).to_vec()
    }

    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String> {
        rcgen::SigningKey::sign(&self.0, message).map_err(|err| err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The CSR the device signs verifies, carries the device's key, and the
    /// rustls signer signs with the same key.
    #[test]
    fn a_device_csr_carries_the_device_key_and_verifies() {
        let signer: Arc<dyn DeviceSigner> = Arc::new(SoftwareSigner::generate());
        let key = DeviceKeyData::of(signer.as_ref()).unwrap();
        let csr = device_csr(&key, Arc::clone(&signer)).unwrap();
        let parsed = rcgen::CertificateSigningRequestParams::from_der(&csr.into())
            .expect("the self-signature verifies");
        assert_eq!(
            rcgen::PublicKeyData::subject_public_key_info(&parsed.public_key),
            rcgen::PublicKeyData::subject_public_key_info(&key)
        );
        let tls_key = DeviceSigningKey(signer);
        assert!(
            rustls::sign::SigningKey::choose_scheme(&tls_key, &[SignatureScheme::ED25519])
                .is_none(),
            "only P-256 is offered"
        );
        let tls_signer = rustls::sign::SigningKey::choose_scheme(
            &tls_key,
            &[SignatureScheme::ECDSA_NISTP256_SHA256],
        )
        .unwrap();
        assert!(!tls_signer.sign(b"transcript").unwrap().is_empty());
    }

    #[test]
    fn tickets_and_keys_are_checked_before_any_dial() {
        struct Compressed;
        impl DeviceSigner for Compressed {
            fn public_point(&self) -> Vec<u8> {
                vec![0x02; 33]
            }
            fn sign(&self, _: &[u8]) -> Result<Vec<u8>, String> {
                Err("unused".to_owned())
            }
        }
        assert!(parse_ticket(&"ab".repeat(32)).is_ok());
        assert!(parse_ticket("abc").is_err());
        assert!(parse_ticket(&"zz".repeat(32)).is_err());
        assert!(DeviceKeyData::of(&Compressed).is_err());
    }

    /// An iroh target enrolls over its endpoint against the CA pinned at
    /// pairing, and only with one; a plaintext lane never enrolls.
    #[cfg(feature = "iroh")]
    #[tokio::test]
    async fn an_iroh_target_enrolls_by_its_endpoint_against_the_pinned_ca() {
        let key = iroh::SecretKey::generate().public();
        let id = key.to_string();
        let ca = format!("sha256:{}", "cd".repeat(32));
        let (route, pinned) = enroll_route(&Target::iroh(id.clone(), Some(ca.clone())))
            .await
            .expect("planned");
        assert_eq!(pinned, ca);
        let EnrollRoute::Iroh(dial) = route else {
            panic!("an iroh target enrolls over iroh");
        };
        assert_eq!(dial.endpoint_id, key);

        let unpinned = enroll_route(&Target::iroh(id, None)).await;
        assert!(
            unpinned.is_err_and(|error| error.contains("certificate authority pinned")),
            "enrollment never learns the CA from the reply"
        );
        let ws = enroll_route(&Target::ws("wss://mini:8787")).await;
        assert!(ws.is_err_and(|error| error.contains("quic:// or iroh://")));
    }
}
