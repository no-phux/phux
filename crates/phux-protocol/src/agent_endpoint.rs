//! The provider endpoint of an agent session: where its program's own server
//! listens, and the credential it takes.
//!
//! `AGENT_SESSION_ENDPOINT` (command tag `0x5a`, behind
//! `features_ext2.AGENT_SESSION_ENDPOINT`) names one `AgentSession` resource.
//! The server reads the endpoint its provider registers for the user and
//! environment the session's program runs with, and answers one
//! [`EndpointAnswer`] in `CommandValue::AgentEndpoint` (value tag `0x13`).
//! Which providers have an endpoint, where it is registered, and how it
//! authenticates are the provider's manifest data, never this crate's.
//!
//! The answer carries a credential with full control of that provider's
//! server, so [`EndpointSecret`] and every type holding it print redacted
//! under `Debug`, and the secret is zeroed on drop. The rules for who may ask
//! are in `docs/agent-security.md#agent-provider-endpoints`.
//!
//! Answers are bounded JSON. They tolerate unknown fields and fold an
//! unknown refusal code or auth scheme to `unknown`.

use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

/// Largest encoded [`EndpointAnswer`].
pub const MAX_ENDPOINT_ANSWER_BYTES: usize = 16 * 1024;

/// A credential value. `Debug` never prints it; it is zeroed on drop.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EndpointSecret(String);

impl EndpointSecret {
    /// Wrap `value`.
    #[must_use]
    pub const fn new(value: String) -> Self {
        Self(value)
    }

    /// The value, for the one place that sends it to the provider.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for EndpointSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EndpointSecret(<redacted>)")
    }
}

impl Drop for EndpointSecret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

/// How a client authenticates to the endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "scheme", rename_all = "snake_case")]
pub enum EndpointAuth {
    /// The provider's server takes no credential.
    None,
    /// HTTP Basic: `Authorization: Basic base64(username:password)`.
    Basic {
        /// The user name the provider expects.
        username: String,
        /// The password.
        password: EndpointSecret,
    },
    /// A scheme this build does not know: a newer server's answer.
    #[serde(other)]
    Unknown,
}

/// One provider endpoint: a loopback HTTP server on the session's host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderEndpoint {
    /// The session's provider slug, as the session declared it.
    pub provider: String,
    /// `http://<loopback host>:<port>`, normalized, with no path, user,
    /// query, or fragment. It names the session's host: a remote client
    /// reaches it through a port forward to [`Self::port`].
    pub url: String,
    /// The TCP port of [`Self::url`].
    pub port: u16,
    /// How to authenticate.
    pub auth: EndpointAuth,
}

/// Why the server returned no endpoint. A missing resource or a refused
/// grant is a command error instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndpointRefusalCode {
    /// The session declares no provider, or its provider's data names no
    /// endpoint.
    NoEndpoint,
    /// The caller is not on the owner socket and this server does not
    /// forward TCP (`[forward] tcp = false`), so it could not reach the
    /// endpoint.
    ForwardDisabled,
    /// The session's parent Terminal has no live program whose environment
    /// the server can read.
    NoProcess,
    /// The program runs with a server of its own rather than the shared
    /// one the registration describes, or the server cannot tell.
    NotSharedService,
    /// No registration file exists where the program's environment puts it.
    Missing,
    /// The registration file is not one this server's user owns and only
    /// it can write.
    Untrusted,
    /// The registration file is unreadable, too large, not JSON, or lacks
    /// a field the provider's data names.
    Malformed,
    /// The registration names a process that has exited or a port nothing
    /// listens on.
    Stale,
    /// The registered URL is not plain HTTP on a loopback address.
    NotLoopback,
    /// A code this build does not know.
    #[serde(other)]
    Unknown,
}

impl EndpointRefusalCode {
    /// The wire word, e.g. `"not_loopback"`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoEndpoint => "no_endpoint",
            Self::ForwardDisabled => "forward_disabled",
            Self::NoProcess => "no_process",
            Self::NotSharedService => "not_shared_service",
            Self::Missing => "missing",
            Self::Untrusted => "untrusted",
            Self::Malformed => "malformed",
            Self::Stale => "stale",
            Self::NotLoopback => "not_loopback",
            Self::Unknown => "unknown",
        }
    }
}

/// A typed refusal with a display-only diagnostic that never carries the
/// credential.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointRefusal {
    /// What went wrong.
    pub code: EndpointRefusalCode,
    /// Display-only detail; never parse it.
    #[serde(default)]
    pub message: String,
}

/// The answer to `AGENT_SESSION_ENDPOINT`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EndpointAnswer {
    /// The endpoint.
    Endpoint(ProviderEndpoint),
    /// No endpoint, and why.
    Refused(EndpointRefusal),
}

impl EndpointAnswer {
    /// A refusal with `code` and `message`.
    #[must_use]
    pub fn refused(code: EndpointRefusalCode, message: impl Into<String>) -> Self {
        Self::Refused(EndpointRefusal {
            code,
            message: message.into(),
        })
    }
}

/// `url` as a normalized loopback HTTP origin and its port, or `None`.
///
/// Admits only `http://` with host `127.0.0.1` (any `127/8` address),
/// `[::1]`, or `localhost`, an explicit nonzero port, and nothing after it
/// but an optional `/`. User info, a query, a fragment, a path, and every
/// other scheme or host are refused, so a registration cannot send a client
/// anywhere but this machine's loopback.
#[must_use]
pub fn loopback_http(url: &str) -> Option<(String, u16)> {
    let rest = url.strip_prefix("http://")?;
    let authority = rest.strip_suffix('/').unwrap_or(rest);
    if authority.is_empty() || authority.contains(['/', '?', '#', '@', '%']) {
        return None;
    }
    let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, after) = bracketed.split_once(']')?;
        (host, after.strip_prefix(':')?)
    } else {
        authority.rsplit_once(':')?
    };
    if !is_loopback_host(host) || port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let port: u16 = port.parse().ok().filter(|port| *port != 0)?;
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_ascii_lowercase()
    };
    Some((format!("http://{host}:{port}"), port))
}

fn is_loopback_host(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback() && host_is_canonical(host, ip))
}

/// An address spelled as Rust prints it, so `127.000.0.1` and `0:0::1`
/// are refused rather than reinterpreted.
fn host_is_canonical(host: &str, ip: std::net::IpAddr) -> bool {
    ip.to_string() == host
}

pub(crate) fn encode_answer(answer: &EndpointAnswer) -> zeroize::Zeroizing<Vec<u8>> {
    zeroize::Zeroizing::new(serde_json::to_vec(answer).unwrap_or_default())
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum EndpointDecodeError {
    TooLarge,
    Invalid,
    /// Well-formed JSON naming an answer kind this build does not know.
    Unsupported,
}

pub(crate) fn decode_answer(bytes: &[u8]) -> Result<EndpointAnswer, EndpointDecodeError> {
    if bytes.len() > MAX_ENDPOINT_ANSWER_BYTES {
        return Err(EndpointDecodeError::TooLarge);
    }
    serde_json::from_slice(bytes).map_err(|error| {
        if crate::wire::error::names_unknown_json(&error.to_string()) {
            EndpointDecodeError::Unsupported
        } else {
            EndpointDecodeError::Invalid
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn basic() -> EndpointAnswer {
        EndpointAnswer::Endpoint(ProviderEndpoint {
            provider: "acme".to_owned(),
            url: "http://127.0.0.1:4096".to_owned(),
            port: 4096,
            auth: EndpointAuth::Basic {
                username: "acme".to_owned(),
                password: EndpointSecret::new("hunter2-secret".to_owned()),
            },
        })
    }

    #[test]
    fn debug_never_prints_the_password() {
        let answer = basic();
        let printed = format!("{answer:?} {answer:#?}");
        assert!(!printed.contains("hunter2"), "{printed}");
        assert!(printed.contains("<redacted>"), "{printed}");
    }

    #[test]
    fn answers_round_trip_and_fold_unknown_values() {
        let answer = basic();
        let bytes = encode_answer(&answer);
        assert_eq!(decode_answer(&bytes).expect("decodes"), answer);
        let text = std::str::from_utf8(&bytes).expect("utf8");
        assert!(text.contains(r#""kind":"endpoint""#), "{text}");
        assert!(text.contains(r#""scheme":"basic""#), "{text}");

        let newer = br#"{"kind":"refused","code":"quota","message":"m","extra":1}"#;
        assert_eq!(
            decode_answer(newer).expect("decodes"),
            EndpointAnswer::refused(EndpointRefusalCode::Unknown, "m")
        );
        let newer_auth = br#"{"kind":"endpoint","provider":"p","url":"http://127.0.0.1:1","port":1,"auth":{"scheme":"bearer","token":"t"}}"#;
        let EndpointAnswer::Endpoint(endpoint) = decode_answer(newer_auth).expect("decodes") else {
            panic!("endpoint");
        };
        assert_eq!(endpoint.auth, EndpointAuth::Unknown);
        assert!(matches!(
            decode_answer(br#"{"kind":"redirect"}"#),
            Err(EndpointDecodeError::Unsupported)
        ));
        assert!(matches!(
            decode_answer(b"{"),
            Err(EndpointDecodeError::Invalid)
        ));
        let huge = vec![b' '; MAX_ENDPOINT_ANSWER_BYTES + 1];
        assert!(matches!(
            decode_answer(&huge),
            Err(EndpointDecodeError::TooLarge)
        ));
    }

    #[test]
    fn only_plain_http_on_loopback_is_an_endpoint() {
        for (url, normalized, port) in [
            ("http://127.0.0.1:4096", "http://127.0.0.1:4096", 4096),
            ("http://127.0.0.1:4096/", "http://127.0.0.1:4096", 4096),
            ("http://127.1.2.3:9", "http://127.1.2.3:9", 9),
            ("http://[::1]:49374", "http://[::1]:49374", 49374),
            ("http://LocalHost:80", "http://localhost:80", 80),
        ] {
            assert_eq!(
                loopback_http(url),
                Some((normalized.to_owned(), port)),
                "{url}"
            );
        }
        for url in [
            "https://127.0.0.1:4096",
            "http://10.0.0.1:4096",
            "http://0.0.0.0:4096",
            "http://example.com:4096",
            "http://localhost.example.com:4096",
            "http://127.0.0.1",
            "http://127.0.0.1:0",
            "http://127.0.0.1:99999",
            "http://127.0.0.1:4096/api",
            "http://127.0.0.1:4096?x=1",
            "http://127.0.0.1:4096#f",
            "http://user:pw@127.0.0.1:4096",
            "http://127.000.0.1:4096",
            "http://[0:0::1]:4096",
            "http://[::ffff:127.0.0.1]:4096",
            "http://127.0.0.1:+80",
            "http://127.0.0.1:%34",
            "ftp://127.0.0.1:21",
            "",
        ] {
            assert_eq!(loopback_http(url), None, "{url}");
        }
    }
}
