//! Host-originated background push (ADR-0155).
//!
//! A suspended phone registers a *push grant* under `phux.push/v1/<device>`
//! ([background push](../../../docs/protocol-files.md#background-push)):
//! its gateway, a bearer that gateway minted, and the id the phone knows this
//! server by. When an agent asks (or turns `blocked` on screen evidence), a
//! held action waits, or an opted-in turn finishes, and the grant's writing
//! connection is gone, the server posts a content-free notice to the gateway,
//! which forwards it to APNs. The server never holds APNs credentials, the
//! gateway never sees terminal bytes, and a still-connected phone gets
//! nothing.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use phux_protocol::ids::ResourceId as WireResourceId;
use phux_protocol::wire::frame::{LIVE_GRANT_KEY_PREFIX, PUSH_GRANT_KEY_PREFIX, Scope};
use serde::Deserialize;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tracing::{debug, warn};

use crate::state::{ClientId, ServerState, SharedState};

/// One round trip to the gateway, connect included.
const SEND_TIMEOUT: Duration = Duration::from_secs(10);
/// Registered devices per server. More is a misbehaving client, not a fleet.
const MAX_GRANTS: usize = 32;
const MIN_GRANT_BYTES: usize = 16;
const MAX_GRANT_BYTES: usize = 256;
const MAX_HOST_BYTES: usize = 128;
const MAX_GATEWAY_BYTES: usize = 512;

/// The value a device writes under its grant key.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct GrantValue {
    /// Where to post: `https://...`, or `http://` on loopback only.
    pub(crate) gateway: String,
    /// The bearer secret the gateway minted for this device.
    pub(crate) grant: String,
    /// The id the device knows this server by; echoed so a tap routes.
    pub(crate) host: String,
    /// Opt-in: also push when an agent finishes. Absent means no, so a
    /// grant written before the field existed still parses.
    #[serde(default)]
    pub(crate) finished: bool,
}

/// Whether a metadata write names a push grant or a Live Activity grant.
pub(crate) fn is_grant_key(scope: &Scope, key: &str) -> bool {
    matches!(scope, Scope::Global)
        && (key.starts_with(PUSH_GRANT_KEY_PREFIX) || key.starts_with(LIVE_GRANT_KEY_PREFIX))
}

/// Parse and bound a grant value; a refusal names what is wrong.
pub(crate) fn parse_grant(value: &[u8]) -> Result<GrantValue, String> {
    let grant: GrantValue = serde_json::from_slice(value).map_err(|err| {
        format!("push grant is not a JSON object with gateway, grant, host: {err}")
    })?;
    if grant.grant.len() < MIN_GRANT_BYTES || grant.grant.len() > MAX_GRANT_BYTES {
        return Err(format!(
            "push grant secret must be {MIN_GRANT_BYTES}..={MAX_GRANT_BYTES} bytes"
        ));
    }
    if !grant
        .grant
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err("push grant secret must be URL-safe ASCII".to_owned());
    }
    if grant.host.is_empty() || grant.host.len() > MAX_HOST_BYTES {
        return Err(format!(
            "push grant host must be 1..={MAX_HOST_BYTES} bytes"
        ));
    }
    if grant.gateway.len() > MAX_GATEWAY_BYTES {
        return Err(format!(
            "push gateway must be at most {MAX_GATEWAY_BYTES} bytes"
        ));
    }
    Gateway::parse(&grant.gateway)?;
    Ok(grant)
}

/// A gateway URL, reduced to what one POST needs.
#[derive(Debug, PartialEq, Eq)]
struct Gateway {
    tls: bool,
    host: String,
    port: u16,
    path: String,
}

impl Gateway {
    /// `https://host[:port][/path]`, or `http://` when the host is loopback
    /// (a local gateway under test). No userinfo, no empty host.
    fn parse(url: &str) -> Result<Self, String> {
        let (tls, rest) = if let Some(rest) = url.strip_prefix("https://") {
            (true, rest)
        } else if let Some(rest) = url.strip_prefix("http://") {
            (false, rest)
        } else {
            return Err("push gateway must be an https:// URL".to_owned());
        };
        let (authority, path) = rest
            .find('/')
            .map_or((rest, "/"), |at| (&rest[..at], &rest[at..]));
        if authority.is_empty() || authority.contains('@') {
            return Err("push gateway URL has no usable host".to_owned());
        }
        let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
            let (host, after) = bracketed
                .split_once(']')
                .ok_or_else(|| "push gateway URL has an unclosed IPv6 host".to_owned())?;
            (host, after.strip_prefix(':'))
        } else {
            match authority.rsplit_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            }
        };
        let port = match port {
            Some(port) => port
                .parse::<u16>()
                .map_err(|_| "push gateway URL has an invalid port".to_owned())?,
            None if tls => 443,
            None => 80,
        };
        if host.is_empty() {
            return Err("push gateway URL has no usable host".to_owned());
        }
        if !tls && !matches!(host, "127.0.0.1" | "::1" | "localhost") {
            return Err("push gateway must be https (http is allowed only on loopback)".to_owned());
        }
        Ok(Self {
            tls,
            host: host.to_owned(),
            port,
            path: path.to_owned(),
        })
    }
}

/// Which connection wrote each grant key, and the last ask each key was
/// pushed for on each pane. The grant values themselves live in the metadata
/// store, so a device lists, reads, and deletes its own key as ordinary L3.
#[derive(Debug, Default)]
pub(crate) struct PushGrants {
    setters: HashMap<String, ClientId>,
    last_ask: HashMap<(String, WireResourceId), String>,
    /// What each Live Activity grant's card was last sent.
    synced: HashMap<String, live::Counts>,
}

impl PushGrants {
    /// Record who wrote `key`. False when the registry is full and `key`
    /// is new; a rewrite of an existing key always lands.
    pub(crate) fn register(&mut self, key: &str, client: ClientId) -> bool {
        if !self.setters.contains_key(key) && self.setters.len() >= MAX_GRANTS {
            return false;
        }
        self.setters.insert(key.to_owned(), client);
        true
    }

    /// The key was deleted.
    pub(crate) fn forget(&mut self, key: &str) {
        self.setters.remove(key);
        self.last_ask.retain(|(grant, _), _| grant != key);
        self.synced.remove(key);
    }

    /// Whether `ask_id` on `pane` has not been pushed to `key` yet; records it.
    fn claim(&mut self, key: &str, pane: &WireResourceId, ask_id: &str) -> bool {
        let slot = (key.to_owned(), pane.clone());
        if self.last_ask.get(&slot).is_some_and(|last| last == ask_id) {
            return false;
        }
        self.last_ask.insert(slot, ask_id.to_owned());
        true
    }

    /// The ask on `pane` was retracted or the pane is gone: the same ask id
    /// asked again there is a new ask (an integration may reuse one, or none).
    pub(crate) fn forget_pane(&mut self, pane: &WireResourceId) {
        self.last_ask.retain(|(_, asked), _| asked != pane);
    }
}

/// What a notice is about. The wire spelling is in [`send`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Notice<'a> {
    /// A structured ask on a pane, pushed once per ask id per pane per
    /// device until it is retracted.
    Ask(&'a WireResourceId, &'a str),
    /// The agent is blocked on the person with no structured ask behind it
    /// (a screen rule matched a prompt). Every device hears it; once per
    /// episode, because only the edge into `blocked` sends it.
    Blocked,
    /// An agent finished its turn; only grants that opted in hear it.
    Finished,
    /// A held action (its approval id) awaits a decision. Every device
    /// hears it; each id is minted fresh, so once.
    Approve(&'a str),
}

/// The ask id a [`Notice::Blocked`] carries: the gateway wants a question
/// for an alert, and no real ask exists to name. A reply pinned to it is
/// refused by the phone (no question has this id), which then opens the pane.
pub(crate) const BLOCKED_QUESTION: &str = "blocked";

/// The `pane` an approval that names no single Terminal carries.
pub(crate) const SERVER_PANE: &str = "server";

/// Every grant under `prefix` that parses, with its key and whether the
/// connection that wrote it is still here. A key whose value no longer
/// parses (rewritten by hand) is skipped, not refused.
fn grants(s: &ServerState, prefix: &str) -> Vec<(String, GrantValue, bool)> {
    s.metadata()
        .list(&Scope::Global)
        .into_iter()
        .filter(|key| key.starts_with(prefix))
        .filter_map(|key| {
            let grant = parse_grant(&s.metadata().get(&Scope::Global, &key)?).ok()?;
            let live = s
                .push_grants()
                .setters
                .get(&key)
                .is_some_and(|client| s.client_connection_cancellation(*client).is_some());
            Some((key, grant, live))
        })
        .collect()
}

/// The grants to push `notice` to: every registered device whose writing
/// connection is gone, filtered by [`Notice`].
pub(crate) fn targets(s: &mut ServerState, notice: Notice<'_>) -> Vec<GrantValue> {
    let mut out = Vec::new();
    for (key, grant, live) in grants(s, PUSH_GRANT_KEY_PREFIX) {
        if live {
            continue;
        }
        let wanted = match notice {
            Notice::Ask(pane, ask_id) => s.push_grants_mut().claim(&key, pane, ask_id),
            Notice::Blocked | Notice::Approve(_) => true,
            Notice::Finished => grant.finished,
        };
        if wanted {
            out.push(grant);
        }
    }
    out
}

/// An ask was broadcast for `pane`: post it to every absent device.
pub(crate) fn on_asked(state: &SharedState, pane: &WireResourceId, ask_id: &str) {
    let notice = Notice::Ask(pane, ask_id);
    let targets = state.with_mut(|s| targets(s, notice));
    post(targets, &encode_pane(pane), notice);
}

pub(crate) fn on_approval(s: &mut ServerState, pane: Option<&WireResourceId>, id: &str) {
    let targets = targets(s, Notice::Approve(id));
    let pane = pane.map_or_else(|| SERVER_PANE.to_owned(), encode_pane);
    post(targets, &pane, Notice::Approve(id));
}

/// The pane's agent record is about to change from `before` to `after`.
///
/// Into `blocked`, with no structured ask pending on the pane: every absent
/// device hears that the agent needs the person. An agent known only by its
/// screen (a rule matched a permission prompt) never sends an ask, so this
/// is the only way its block reaches a phone that is not connected. With an
/// ask pending, [`on_asked`] already sent it.
///
/// `working` straight to `done`: devices that opted in hear the agent
/// finished. `unknown` is a record cleared or a pane closing, and a second
/// `done` (or `done`, `idle`, `done`) has no `working` before it, so one run
/// pushes once with no ledger to keep.
/// ponytail: `idle` after `working` is not counted, because the screen rules
/// fall back to `idle` and flicker; an agent known only by its screen never
/// pushes a finish. Count `idle` behind a debounce if that turns out to matter.
pub(crate) fn on_agent_record(
    s: &mut ServerState,
    pane: &WireResourceId,
    before: Option<&[u8]>,
    after: &[u8],
) {
    use phux_agent_session::state::stored_state;
    let before = stored_state(before);
    let after = stored_state(Some(after));
    let notice = match (before.as_deref(), after.as_deref()) {
        (Some("blocked"), _) => return,
        (_, Some("blocked")) => {
            let asked = s
                .idspace
                .resource_from_wire(pane)
                .is_some_and(|terminal| s.agent_is_asked(terminal));
            if asked {
                return;
            }
            Notice::Blocked
        }
        (Some("working"), Some("done")) => Notice::Finished,
        _ => return,
    };
    let targets = targets(s, notice);
    post(targets, &encode_pane(pane), notice);
}

/// One send per target, each its own task; nothing here waits. Off a runtime
/// (a test driving the store directly) nothing is sent.
fn post(targets: Vec<GrantValue>, pane: &str, notice: Notice<'_>) {
    if targets.is_empty() {
        return;
    }
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let (action, question) = wire_notice(notice);
    for target in targets {
        let pane = pane.to_owned();
        let question = question.map(str::to_owned);
        runtime.spawn(async move {
            match send(&target, &pane, action, question.as_deref()).await {
                Ok(status) if (200..300).contains(&status) => {
                    debug!(host = %target.host, %pane, action, "push: delivered to gateway");
                }
                Ok(status) => warn!(host = %target.host, status, action, "push: gateway refused"),
                Err(err) => warn!(host = %target.host, %err, action, "push: send failed"),
            }
        });
    }
}

/// The notice's `action` and `question` on the wire. An ask asks for a
/// reply; a block opens the pane; a finish names no question at all.
const fn wire_notice(notice: Notice<'_>) -> (&'static str, Option<&str>) {
    match notice {
        Notice::Ask(_, ask_id) => ("reply", Some(ask_id)),
        Notice::Blocked => ("open", Some(BLOCKED_QUESTION)),
        Notice::Finished => ("finished", None),
        Notice::Approve(id) => ("approve", Some(id)),
    }
}

/// The spelling the `UniFFI` binding hands a phone for a terminal
/// (`phux-client-ffi::projection::id::encode`), so the pane in a push is the
/// key the phone already holds.
fn encode_pane(id: &WireResourceId) -> String {
    match id {
        WireResourceId::Local { id } => format!("local:{id}"),
        WireResourceId::Satellite { host, id } => format!("satellite:{}:{id}", host.as_str()),
    }
}

/// One `POST` of the content-free notice; the HTTP status on success.
///
/// A hand-rolled HTTP/1.1 exchange over `tokio-rustls`: one request, one
/// status line, `Connection: close`. The server has no other HTTP client
/// and this is the only call.
/// ponytail: no redirects, no keep-alive, no body parse; switch to a real
/// client if the gateway contract grows past one POST.
///
/// `action` and `question` come from [`wire_notice`]. A gateway that
/// predates `finished` refuses that notice (400) instead of alerting it as
/// an ask.
pub(crate) async fn send(
    target: &GrantValue,
    pane: &str,
    action: &str,
    question: Option<&str>,
) -> Result<u16, String> {
    let mut body = serde_json::json!({
        "schema_version": 1,
        "host": target.host,
        "pane": pane,
        "action": action,
    });
    if let Some(question) = question {
        body["question"] = question.into();
    }
    post_json(target, &body).await
}

/// One `POST` of `body` to the grant's gateway; the HTTP status on success.
async fn post_json(target: &GrantValue, body: &serde_json::Value) -> Result<u16, String> {
    let gateway = Gateway::parse(&target.gateway)?;
    let body = body.to_string();
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {grant}\r\n\
         Content-Type: application/json\r\nContent-Length: {len}\r\n\
         User-Agent: phux-server/{version}\r\nConnection: close\r\n\r\n{body}",
        path = gateway.path,
        host = gateway.host,
        grant = target.grant,
        len = body.len(),
        version = env!("CARGO_PKG_VERSION"),
    );
    tokio::time::timeout(SEND_TIMEOUT, async {
        let tcp = TcpStream::connect((gateway.host.as_str(), gateway.port))
            .await
            .map_err(|err| format!("connect {}:{}: {err}", gateway.host, gateway.port))?;
        if gateway.tls {
            let name = rustls::pki_types::ServerName::try_from(gateway.host.clone())
                .map_err(|err| format!("gateway host is not a valid TLS name: {err}"))?;
            let mut tls = connector()?
                .connect(name, tcp)
                .await
                .map_err(|err| format!("TLS to {}: {err}", gateway.host))?;
            exchange(&mut tls, &request).await
        } else {
            let mut tcp = tcp;
            exchange(&mut tcp, &request).await
        }
    })
    .await
    .map_err(|_| {
        format!(
            "no reply from {} within {}s",
            gateway.host,
            SEND_TIMEOUT.as_secs()
        )
    })?
}

fn connector() -> Result<tokio_rustls::TlsConnector, String> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(phux_dial::tls::provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|err| format!("build TLS client config: {err}"))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(tokio_rustls::TlsConnector::from(Arc::new(config)))
}

/// Write `request`, read the status line, and return its code.
async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    request: &str,
) -> Result<u16, String> {
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|err| format!("write: {err}"))?;
    let mut head = Vec::with_capacity(256);
    let mut buf = [0u8; 256];
    while !head.windows(2).any(|w| w == b"\r\n") {
        let n = stream
            .read(&mut buf)
            .await
            .map_err(|err| format!("read: {err}"))?;
        if n == 0 {
            break;
        }
        head.extend_from_slice(&buf[..n]);
        if head.len() > 4096 {
            break;
        }
    }
    let line = String::from_utf8_lossy(&head);
    let line = line.lines().next().unwrap_or_default();
    let status = line
        .strip_prefix("HTTP/1.")
        .and_then(|rest| rest.get(2..5))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| format!("not an HTTP status line: {line:?}"))?;
    Ok(status)
}

pub(crate) mod live;

#[cfg(test)]
mod tests;
