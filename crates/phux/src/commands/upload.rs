//! Thin headless upload consumer. File retention and replay belong to the managed helper.
use std::process::ExitCode;

use phux_client::upload::{UploadOutcome, UploadReceipt};

/// The file path or the extension is not one an upload can start with.
pub(crate) fn source_error(
    file: &std::path::Path,
    extension: Option<&str>,
) -> Option<&'static str> {
    let bad_ext = extension.is_some_and(|ext| {
        ext.is_empty() || ext.len() > 16 || !ext.bytes().all(|byte| byte.is_ascii_alphanumeric())
    });
    (file.as_os_str().is_empty() || bad_ext).then_some(
        "the file path must not be empty and extension must be 1–16 ASCII alphanumeric characters",
    )
}

pub(crate) fn print_receipt(receipt: &UploadReceipt, json: bool) -> ExitCode {
    let completed = receipt.outcome == UploadOutcome::Completed;
    if json {
        let document = phux_client::upload::UploadDocument {
            schema_version: phux_client::agent::document::V1,
            receipt,
        };
        outln!("{}", serde_json::json!(document));
    } else if let Some(path) = &receipt.path {
        outln!("{path}");
    }
    if completed {
        ExitCode::SUCCESS
    } else {
        let outcome = match receipt.outcome {
            phux_client::upload::UploadOutcome::Refused => "refused",
            _ => "outcome unknown",
        };
        warn!(
            "upload {outcome}: {}; do not blindly retry",
            receipt.message
        );
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_client::attach::{QuicDial, WsDial};
    use phux_client_runtime::runtime::Transport;
    use phux_dial::TlsClientIdentity;

    #[test]
    fn managed_target_preserves_local_path_and_remote_credentials() {
        assert_eq!(
            managed_target(Dial::uds(std::path::Path::new("/tmp/private.sock"))),
            Target::uds("/tmp/private.sock")
        );
        for trust in [
            CertTrust::SkipVerify,
            CertTrust::Pinned("leaf".into()),
            CertTrust::Authority { ca: "ca".into() },
        ] {
            let target = managed_target(Dial::Ws(WsDial {
                url: "wss://host:8787".into(),
                token: Some("abcd".into()),
                trust: trust.clone(),
                tls_server_name: Some("sni".into()),
                identity: Some(TlsClientIdentity::None),
            }));
            assert_eq!(target.transport, Transport::Ws("wss://host:8787".into()));
            assert_eq!(target.token.as_deref(), Some("abcd"));
            assert_eq!(target.tls_server_name.as_deref(), Some("sni"));
            match trust {
                CertTrust::SkipVerify => assert!(target.cert_fingerprint.is_none()),
                CertTrust::Pinned(_) => {
                    assert_eq!(target.cert_fingerprint.as_deref(), Some("leaf"));
                }
                CertTrust::Authority { .. } => {
                    assert_eq!(target.authority.ca.as_deref(), Some("ca"));
                }
            }
        }
        let target = managed_target(Dial::Quic(QuicDial {
            addr: "127.0.0.1:8788".parse().unwrap(),
            alternates: Vec::new(),
            server_name: "relay".into(),
            token: Some(vec![0, 15, 255]),
            trust: CertTrust::Pinned("relay-leaf".into()),
            identity: Some(TlsClientIdentity::None),
            inner: Some(phux_dial::quic::InnerTls {
                trust: CertTrust::Authority {
                    ca: "server-ca".into(),
                },
                identity: TlsClientIdentity::None,
                server_name: "server-route".into(),
            }),
        }));
        assert_eq!(target.transport, Transport::Quic("127.0.0.1:8788".into()));
        assert_eq!(target.token.as_deref(), Some("000fff"));
        assert_eq!(target.cert_fingerprint.as_deref(), Some("relay-leaf"));
        assert_eq!(target.authority.ca.as_deref(), Some("server-ca"));
        assert_eq!(target.authority.route.as_deref(), Some("server-route"));
        assert_eq!(target.tls_server_name.as_deref(), Some("relay"));
    }

    /// A direct QUIC dial must not come back as a relay route: the runtime
    /// reads any TLS server name as one and would refuse the plan
    /// for want of a CA pin.
    #[test]
    fn managed_target_keeps_a_direct_quic_dial_direct() {
        let target = managed_target(Dial::Quic(QuicDial {
            addr: "127.0.0.1:8788".parse().unwrap(),
            alternates: Vec::new(),
            server_name: "localhost".into(),
            token: Some(vec![0, 15, 255]),
            trust: CertTrust::SkipVerify,
            identity: Some(TlsClientIdentity::None),
            inner: None,
        }));
        assert_eq!(target.tls_server_name, None);
        assert_eq!(target.authority.route, None);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let plan = rt.block_on(target.plan()).unwrap();
        let Dial::Quic(quic) = plan else {
            panic!("a quic target plans a quic dial");
        };
        assert!(quic.inner.is_none());
        assert_eq!(quic.server_name, "localhost");
    }
}
