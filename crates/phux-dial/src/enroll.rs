//! The client half of the enrollment ALPN.
//!
//! See `docs/remote.md#pairing-with-a-link`: one QUIC connection under
//! [`ENROLL_ALPN`] carrying one request, and the checks every client applies
//! to the reply before it stores anything.

use std::net::SocketAddr;

use phux_protocol::enroll::{MAX_REPLY, Reply, Request};
use phux_protocol::policy::ENROLL_ALPN;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, UnixTime};

use crate::DialError;
use crate::tls::{CertTrust, TlsClientIdentity};

/// How long a finished exchange waits to see its close sent. The reply is
/// already in hand; a full drain is 3 PTO, which on a loaded host (an RTT
/// estimate of seconds) has outlasted the caller's whole dial budget.
pub(crate) const CLOSE_DRAIN: std::time::Duration = std::time::Duration::from_secs(1);

/// Where an enrollment goes: the server's QUIC listener and how to trust it.
#[derive(Debug, Clone)]
pub struct EnrollDial {
    /// The listener's `HOST:PORT`.
    pub addr: SocketAddr,
    /// The name's other addresses, dialed too when [`Self::addr`] does not
    /// answer at once (see [`crate::QuicDial::alternates`]).
    pub alternates: Vec<SocketAddr>,
    /// TLS server name offered in SNI.
    pub server_name: String,
    /// How to trust the server's certificate (its CA pin when the link
    /// carried one); through a relay, how to trust the relay.
    pub trust: CertTrust,
    /// Through a relay: the server, end to end. The
    /// exchange then runs inside that session, under the enrollment ALPN.
    pub inner: Option<crate::quic::InnerTls>,
}

/// Closed, payload-free milestones of one enrollment exchange.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnrollPhase {
    /// Encode the request and prepare its endpoint and pinned TLS client.
    Prepare,
    /// Wait for the direct QUIC handshake.
    Connect,
    /// Wait for the relayed end-to-end session.
    RelayConnect,
    /// Open the direct enrollment stream.
    OpenStream,
    /// Write the request and finish/flush its sending side.
    Write,
    /// Read the complete bounded reply.
    Read,
    /// Drain the close under the existing one-second limit.
    Drain,
    /// Decode the reply.
    Decode,
}

/// Send one enrollment request and return the issued PEM chain, unchecked;
/// pass it to [`check_issued_chain`] before storing it.
///
/// # Errors
///
/// [`DialError::AuthRefused`] when the server refused (a consumed, expired,
/// or unknown ticket, or a rejected request), and the usual dial errors.
pub async fn enroll(d: &EnrollDial, request: &Request) -> Result<String, DialError> {
    enroll_observed(d, request, |_| {}).await
}

/// [`enroll`] with synchronous, payload-free phase observations.
///
/// The observer must not block. It receives no request, reply, address or error.
/// A phase is emitted immediately before its operation, so cancellation leaves
/// the last active boundary visible without changing deadlines or wire behavior.
///
/// # Errors
///
/// The same errors as [`enroll`].
pub async fn enroll_observed(
    d: &EnrollDial,
    request: &Request,
    observe: impl Fn(EnrollPhase) + Sync,
) -> Result<String, DialError> {
    observe(EnrollPhase::Prepare);
    let encoded = request
        .encode()
        .map_err(|err| DialError::Connect(format!("enrollment request: {err}")))?;
    if let Some(inner) = &d.inner {
        return enroll_relayed(d, inner, &encoded, &observe).await;
    }
    enroll_direct(d, &encoded, &observe).await
}

async fn enroll_direct(
    d: &EnrollDial,
    encoded: &[u8],
    observe: &(impl Fn(EnrollPhase) + Sync),
) -> Result<String, DialError> {
    observe(EnrollPhase::Connect);
    let order = crate::addrs::attempt_order(d.addr, &d.alternates);
    let (endpoint, conn) = crate::addrs::race(order, crate::addrs::ATTEMPT_DELAY, |addr| {
        connect_one(d, addr)
    })
    .await?;
    let exchanged = direct_request(&conn, encoded, observe).await;
    let reply = match exchanged {
        Ok(bytes) => bytes,
        Err(err) => {
            return Err(conn
                .close_reason()
                .map_or(err, |close| crate::quic::close_error(&close)));
        }
    };
    observe(EnrollPhase::Drain);
    conn.close(0_u32.into(), b"done");
    let _ = tokio::time::timeout(CLOSE_DRAIN, endpoint.wait_idle()).await;
    observe(EnrollPhase::Decode);
    decoded(&reply)
}

/// One enrollment handshake attempt to `addr`, on an endpoint of its own.
async fn connect_one(
    d: &EnrollDial,
    addr: SocketAddr,
) -> Result<(quinn::Endpoint, quinn::Connection), DialError> {
    let mut endpoint = crate::quic::client_endpoint(addr)?;
    let (config, refusal) =
        crate::quic::client_config(&d.trust, Some(&TlsClientIdentity::None), ENROLL_ALPN)?;
    endpoint.set_default_client_config(config);
    let conn = endpoint
        .connect(addr, &d.server_name)
        .map_err(|err| DialError::Connect(format!("dial {addr}: {err}")))?
        .await
        .map_err(|err| {
            crate::tls::authority_refusal(&refusal)
                .unwrap_or_else(|| crate::quic::close_error(&err))
        })?;
    Ok((endpoint, conn))
}

async fn direct_request(
    conn: &quinn::Connection,
    encoded: &[u8],
    observe: &(impl Fn(EnrollPhase) + Sync),
) -> Result<Vec<u8>, DialError> {
    observe(EnrollPhase::OpenStream);
    let (mut send, mut recv) = conn.open_bi().await.map_err(io_lost)?;
    observe(EnrollPhase::Write);
    send.write_all(encoded).await.map_err(io_lost)?;
    send.finish().map_err(io_lost)?;
    observe(EnrollPhase::Read);
    recv.read_to_end(MAX_REPLY).await.map_err(io_lost)
}

/// The exchange inside the end-to-end session through a relay: the request
/// is self-delimiting, and the server ends its side after the reply.
async fn enroll_relayed(
    d: &EnrollDial,
    inner: &crate::quic::InnerTls,
    encoded: &[u8],
    observe: &(impl Fn(EnrollPhase) + Sync),
) -> Result<String, DialError> {
    let outer = crate::QuicDial {
        addr: d.addr,
        alternates: d.alternates.clone(),
        server_name: d.server_name.clone(),
        token: None,
        trust: d.trust.clone(),
        identity: Some(TlsClientIdentity::None),
        inner: None,
    };
    observe(EnrollPhase::RelayConnect);
    let (endpoint, conn, mut stream) =
        crate::quic::dial_relayed(&outer, inner, ENROLL_ALPN).await?;
    // Both messages are self-delimiting: a relay ends the whole splice when
    // either side finishes, so nobody half-closes before the reply is read.
    let exchanged = exchange_inside(&mut stream, encoded, observe).await;
    observe(EnrollPhase::Drain);
    conn.close(0_u32.into(), b"done");
    let _ = tokio::time::timeout(CLOSE_DRAIN, endpoint.wait_idle()).await;
    let reply = exchanged.map_err(io_lost)?;
    observe(EnrollPhase::Decode);
    decoded(&reply)
}

/// One request and its reply inside an end-to-end session. Both are
/// self-delimiting, so nobody half-closes before the reply is read.
pub(crate) async fn exchange_inside<S>(
    stream: &mut S,
    encoded: &[u8],
    observe: &(impl Fn(EnrollPhase) + Sync),
) -> std::io::Result<Vec<u8>>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    observe(EnrollPhase::Write);
    stream.write_all(encoded).await?;
    stream.flush().await?;
    observe(EnrollPhase::Read);
    let mut head = [0_u8; 5];
    stream.read_exact(&mut head).await?;
    let len = usize::try_from(u32::from_be_bytes([head[1], head[2], head[3], head[4]]))
        .unwrap_or(usize::MAX);
    if len > phux_protocol::enroll::MAX_REPLY_BODY {
        return Err(std::io::Error::other("oversized enrollment reply"));
    }
    let mut reply = head.to_vec();
    reply.resize(5 + len, 0);
    stream.read_exact(&mut reply[5..]).await?;
    Ok(reply)
}

pub(crate) fn decoded(reply: &[u8]) -> Result<String, DialError> {
    match Reply::decode(reply)
        .map_err(|err| DialError::Connect(format!("enrollment reply: {err}")))?
    {
        Reply::Issued(chain) => Ok(chain),
        Reply::Refused => Err(DialError::AuthRefused(
            "enrollment refused: the ticket is consumed, expired, or unknown, or the request was rejected"
                .to_owned(),
        )),
    }
}

pub(crate) fn io_lost(err: impl std::fmt::Display) -> DialError {
    DialError::Connect(format!("enrollment exchange: {err}"))
}

/// How long a server holds a `phux pair --confirm` claim for the person's
/// answer, inside the minute a device waits for its reply once sent.
pub const CONFIRM_WAIT: std::time::Duration = std::time::Duration::from_secs(50);

/// The six-digit code both screens of a ticket enrollment show.
///
/// `docs/remote.md#confirming-a-pairing`: SHA-256 over the ticket and
/// `spki`, the DER `SubjectPublicKeyInfo` of the key the device enrolls.
/// Each end already holds both, so no round trip shows it, and a device
/// holding a copied link shows another code because its key differs.
#[must_use]
pub fn pairing_code(ticket: &[u8], spki: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let ticket_len = u64::try_from(ticket.len()).unwrap_or(u64::MAX);
    let digest = Sha256::new()
        .chain_update(b"phux pairing code v1")
        .chain_update(ticket_len.to_be_bytes())
        .chain_update(ticket)
        .chain_update(spki)
        .finalize();
    let code = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]) % 1_000_000;
    format!("{code:06}")
}

/// Check an issued chain as `phux host add` does, and return it parsed.
///
/// `docs/remote.md#adding-a-machine`: exactly two certificates, the leaf
/// carrying `public_key` (the requester's DER `SubjectPublicKeyInfo`) and
/// verifying as a client certificate under the second, valid now, and that
/// second the pinned authority when `pinned_authority` names one.
///
/// # Errors
///
/// A static reason; the reply itself is never echoed.
pub fn check_issued_chain(
    chain_pem: &str,
    public_key: &[u8],
    pinned_authority: Option<&str>,
) -> Result<Vec<CertificateDer<'static>>, &'static str> {
    if chain_pem.contains("PRIVATE KEY") {
        return Err("the reply carries a private key");
    }
    let chain = CertificateDer::pem_slice_iter(chain_pem.as_bytes())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "the reply is not a PEM certificate chain")?;
    let [leaf, ca] = chain.as_slice() else {
        return Err("the reply is not exactly a leaf and its CA");
    };
    let parsed = rustls::server::ParsedCertificate::try_from(leaf)
        .map_err(|_| "the issued certificate does not parse")?;
    if parsed.subject_public_key_info().as_ref() != public_key {
        return Err("the issued certificate does not carry this device's key");
    }
    if let Some(pinned) = pinned_authority
        && !same_authority(&crate::tls::authority_fingerprint(ca), pinned)
    {
        return Err("the issuing CA is not the one this server's certificate chains to");
    }
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(ca.clone())
        .map_err(|_| "the issuing CA does not parse")?;
    let verifier = rustls::server::WebPkiClientVerifier::builder_with_provider(
        std::sync::Arc::new(roots),
        std::sync::Arc::new(crate::tls::provider()),
    )
    .build()
    .map_err(|_| "the issuing CA cannot verify client certificates")?;
    verifier
        .verify_client_cert(leaf, &[], UnixTime::now())
        .map_err(|_| "the issued certificate is not a client certificate valid now")?;
    Ok(chain)
}

fn same_authority(a: &str, b: &str) -> bool {
    let digits = |pin: &str| -> String {
        let pin = pin.trim();
        pin.strip_prefix("sha256:")
            .unwrap_or(pin)
            .chars()
            .filter(char::is_ascii_hexdigit)
            .flat_map(char::to_lowercase)
            .collect()
    };
    let (a, b) = (digits(a), digits(b));
    a.len() == 64 && a == b
}

#[cfg(test)]
mod tests;
