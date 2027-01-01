//! The server's certificate, as pairing reads it and makes it when there is none.

use std::path::PathBuf;

/// The certificate material one pairing run reads and may provision.
pub(super) struct CertificatePaths {
    /// Whether the operator named the certificate (`--cert` or
    /// `PHUX_WS_TLS_CERT`). An operator-supplied cert is used as-is, never
    /// generated over.
    pub(super) operator_supplied: bool,
    /// The certificate whose fingerprint pairing prints.
    pub(super) cert: PathBuf,
    /// The private key beside it.
    pub(super) key: PathBuf,
}

/// Resolve the certificate and key paths: by default the shared paths the
/// server itself reads.
pub(super) fn resolve_certificate_paths(cert: Option<PathBuf>) -> CertificatePaths {
    let (env_cert, env_key) =
        phux_server::transport::tls::operator_tls_paths(|var| std::env::var_os(var));
    let operator_supplied = cert.is_some() || env_cert.is_some();
    let cert = cert
        .or(env_cert)
        .unwrap_or_else(phux_server::transport::tls::default_cert_path);
    let key = env_key.unwrap_or_else(phux_server::transport::tls::default_key_path);
    CertificatePaths {
        operator_supplied,
        cert,
        key,
    }
}

/// Provision the server cert at the default paths if it isn't there yet (issued
/// by the workload CA, ADR-0153, as the server itself would),
/// so the fingerprint printed later is the one the server will actually
/// present. An operator-supplied cert is used as-is, never generated over.
pub(super) fn provision_pairing_certificate(certificate: &CertificatePaths, advertised: &[String]) {
    if certificate.operator_supplied {
        return;
    }
    if let Err(err) = phux_server::transport::tls::ensure_server_identity(
        &certificate.cert,
        &certificate.key,
        advertised,
        &phux_server::workload::WorkloadPaths::from_env(),
    ) {
        warn!("pair: could not provision certificate: {err}");
    }
}

/// Warn when the certificate being fingerprinted does not name the address
/// the link advertises. Widening the SANs rotates the fingerprint
/// every paired device pins, so it stays an explicit operator action.
pub(super) fn warn_on_uncovered_names(
    cert: &std::path::Path,
    key: &std::path::Path,
    advertised: &[String],
) {
    let Ok(uncovered) = phux_server::transport::tls::uncovered_names(cert, advertised) else {
        // Unreadable certificate: the fingerprint read alongside this already
        // reported it. Nothing to add.
        return;
    };
    if uncovered.is_empty() {
        return;
    }
    warn!(
        "pair: this certificate does not name {} — a device that pins \
         its fingerprint is unaffected, but a client that validates the server \
         name (a browser, or curl --cacert) will refuse the handshake.",
        uncovered.join(", ")
    );
    warn!(
        "pair: widening it means a NEW certificate and a NEW fingerprint, \
         which un-pairs every already-paired device. To do it deliberately: rm {} {} \
         && phux pair, then re-pair every device.",
        cert.display(),
        key.display()
    );
}

/// The certificate fingerprint the device pins; an unreadable certificate
/// is reported on stderr and pins nothing.
pub(super) fn read_pairing_fingerprint(cert: &std::path::Path) -> Option<String> {
    phux_server::transport::tls::cert_fingerprint(cert)
        .map_err(|err| warn!("pair: could not read certificate fingerprint: {err}"))
        .ok()
}

/// The workload CA the server's certificate chains to; `None` for
/// a self-signed or operator-supplied leaf.
pub(super) fn read_pairing_authority(cert: &std::path::Path) -> Option<String> {
    phux_server::transport::tls::presented_authority(cert)
        .ok()
        .flatten()
}
