//! Workload client-certificate verification for the QUIC and WebSocket listeners.

use std::sync::{Arc, Mutex, PoisonError};

use rustls::pki_types::CertificateDer;
use rustls::server::danger::ClientCertVerifier;

use super::TlsError;
use crate::workload::ClientRoots;

/// The client-certificate verifier for a workload CA, built from the DER the
/// workload store already read. `phux workload add-key` uses the same one,
/// so enrollment accepts exactly what the handshake accepts.
#[allow(
    clippy::redundant_pub_crate,
    reason = "re-exported from the private tls module"
)]
pub(crate) fn client_verifier(
    ca: &CertificateDer<'static>,
) -> Result<Arc<dyn ClientCertVerifier>, TlsError> {
    roots_verifier(std::slice::from_ref(ca), false)
}

/// A webpki client-certificate verifier over `roots`; `optional` lets the
/// handshake finish without a certificate, though a presented one must
/// still chain to a root.
#[allow(
    clippy::redundant_pub_crate,
    reason = "re-exported from the private tls module"
)]
pub(crate) fn roots_verifier(
    roots: &[CertificateDer<'static>],
    optional: bool,
) -> Result<Arc<dyn ClientCertVerifier>, TlsError> {
    let mut store = rustls::RootCertStore::empty();
    for root in roots {
        store.add(root.clone()).map_err(TlsError::Rustls)?;
    }
    let builder = rustls::server::WebPkiClientVerifier::builder(Arc::new(store));
    if optional {
        builder.allow_unauthenticated()
    } else {
        builder
    }
    .build()
    .map_err(|error| TlsError::ClientVerifier(error.to_string()))
}

/// A listener's client-certificate verifier: [`roots_verifier`] over the
/// host CA and the organization roots as they are at each handshake, rebuilt
/// when they change (`docs/security.md#managed-by-an-organization`). It names
/// no root in its `CertificateRequest`: phux clients present their one
/// identity regardless, and the set changes under a running listener.
#[derive(Debug)]
pub(super) struct WorkloadVerifier {
    roots: ClientRoots,
    optional: bool,
    built: Mutex<Built>,
}

/// The roots a [`WorkloadVerifier`] last built from, and what it built.
type Built = (Arc<[CertificateDer<'static>]>, Arc<dyn ClientCertVerifier>);

impl WorkloadVerifier {
    pub(super) fn new(roots: &ClientRoots, optional: bool) -> Result<Arc<Self>, TlsError> {
        let current = roots.current();
        let verifier = roots_verifier(&current, optional)?;
        Ok(Arc::new(Self {
            roots: roots.clone(),
            optional,
            built: Mutex::new((current, verifier)),
        }))
    }

    /// The verifier for the roots as they are now. A set that fails to
    /// build keeps the last one, with a warning.
    fn current(&self) -> Arc<dyn ClientCertVerifier> {
        let roots = self.roots.current();
        let mut built = self.built.lock().unwrap_or_else(PoisonError::into_inner);
        if !Arc::ptr_eq(&built.0, &roots) {
            match roots_verifier(&roots, self.optional) {
                Ok(verifier) => *built = (roots, verifier),
                Err(error) => {
                    tracing::warn!(%error, "workload client roots changed but do not verify; keeping the previous set");
                }
            }
        }
        Arc::clone(&built.1)
    }

    fn built(&self) -> Arc<dyn ClientCertVerifier> {
        Arc::clone(&self.built.lock().unwrap_or_else(PoisonError::into_inner).1)
    }
}

impl ClientCertVerifier for WorkloadVerifier {
    fn client_auth_mandatory(&self) -> bool {
        !self.optional
    }

    fn root_hint_subjects(&self) -> &[rustls::DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::server::danger::ClientCertVerified, rustls::Error> {
        self.current()
            .verify_client_cert(end_entity, intermediates, now)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        self.built().verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        self.built().verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.built().supported_verify_schemes()
    }
}
