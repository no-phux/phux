//! The browser client the WebSocket listener serves to a plain `GET`
//! (`docs/client-options.md#served-by-the-server`).
//!
//! Each peer's request head is read before the upgrade: a WebSocket upgrade
//! is replayed into the handshake unchanged, anything else is answered from
//! the embedded bundle and closed. Serving needs no credential (the page
//! holds no secret; a link's token rides the `#` fragment, which a browser
//! never sends), and only the bundle's exact paths exist.

use std::io;
use std::net::IpAddr;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::{Buf, Bytes};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};

use super::{HANDSHAKE_DEADLINE, ServerStream, WsAcceptStage, ws_accept_error};

/// Whether this build embeds the browser client: `PHUX_WEB_PKG` named a
/// built `wasm-pack` package at build time (`build.rs`). Without it every
/// path is 404 and share links open through phux.sh instead.
pub const BUNDLED: bool = cfg!(phux_web_bundle);

/// One file of the bundle: request path, content type, bytes.
type Asset = (&'static str, &'static str, &'static [u8]);

#[cfg(all(not(test), phux_web_bundle))]
const BUNDLE: &[Asset] = &[
    (
        "/",
        "text/html; charset=utf-8",
        include_bytes!("../../../../clients/phux-web/index.html"),
    ),
    (
        "/boot.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../../../../clients/phux-web/boot.js"),
    ),
    (
        "/assets/phux-tokens.css",
        "text/css; charset=utf-8",
        include_bytes!("../../../../clients/phux-web/assets/phux-tokens.css"),
    ),
    (
        "/pkg/phux_web.js",
        "text/javascript; charset=utf-8",
        include_bytes!(concat!(env!("PHUX_WEB_PKG_DIR"), "/phux_web.js")),
    ),
    (
        "/pkg/phux_web_bg.wasm",
        "application/wasm",
        include_bytes!(concat!(env!("PHUX_WEB_PKG_DIR"), "/phux_web_bg.wasm")),
    ),
];

#[cfg(all(not(test), not(phux_web_bundle)))]
const BUNDLE: &[Asset] = &[];

/// Tests serve a stand-in, so the 200 path runs without a wasm build.
#[cfg(test)]
pub(super) const BUNDLE: &[Asset] = &[
    ("/", "text/html; charset=utf-8", b"<!doctype html>"),
    ("/pkg/phux_web_bg.wasm", "application/wasm", b"\0asm"),
];

/// Scripts, styles and fetches from this origin only; WebAssembly may
/// compile (the client and its VT engine). `'self'` covers the page's own
/// `wss://`. Inline styles stay: the client styles its overlays through
/// `style` attributes.
pub(super) const CSP: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; \
    style-src 'self' 'unsafe-inline'; img-src 'self' blob: data:; font-src 'self'; \
    connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// A browser's upgrade head is under 2 KiB; anything past this is refused.
const MAX_HEAD: usize = 16 * 1024;

/// How long one whole response may take to send. Without a token anyone can
/// ask, so a peer that never reads gives its socket back this soon.
/// ponytail: the 2.3 MB module needs about 1 Mbit/s to land in time; a
/// slower link fails to load, precompress the module if that bites.
const SEND_DEADLINE: Duration = Duration::from_secs(20);

/// Responses in flight at once, across every listener: past it a request is
/// closed unanswered, so peers that never read cannot pile up tasks and
/// file descriptors outside the admission and connection caps.
pub(super) const MAX_SENDS: usize = 32;
pub(super) static SENDS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(MAX_SENDS);

/// Read the peer's request head. An upgrade comes back to be replayed into
/// the WebSocket handshake; anything else is answered here and gives `None`.
pub(super) async fn route(
    mut stream: ServerStream,
    source_ip: IpAddr,
) -> io::Result<Option<Replayed>> {
    let head = tokio::time::timeout(HANDSHAKE_DEADLINE, read_head(&mut stream))
        .await
        .ok()
        .and_then(Result::ok)
        .ok_or_else(|| ws_accept_error(WsAcceptStage::Upgrade, source_ip))?;
    if is_upgrade(&head) {
        return Ok(Some(Replayed {
            head: Bytes::from(head),
            inner: stream,
        }));
    }
    let Ok(permit) = SENDS.try_acquire() else {
        tracing::debug!(%source_ip, "web client busy; request closed unanswered");
        return Ok(None);
    };
    let (response, body) = respond(&head);
    // Off the admission slot: a slow download must not hold up upgrades.
    tokio::spawn(async move {
        let _permit = permit;
        let sent = tokio::time::timeout(SEND_DEADLINE, async {
            stream.write_all(&response).await?;
            stream.write_all(body).await?;
            stream.shutdown().await
        })
        .await;
        if !matches!(sent, Ok(Ok(()))) {
            tracing::debug!(%source_ip, "web client response not sent in full");
        }
    });
    Ok(None)
}

async fn read_head(stream: &mut ServerStream) -> io::Result<Vec<u8>> {
    let mut head = Vec::with_capacity(2048);
    loop {
        // Only the new bytes, and the three before them, can end the head.
        let from = head.len().saturating_sub(3);
        if head.len() >= MAX_HEAD || stream.read_buf(&mut head).await? == 0 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if head
            .get(from..)
            .is_some_and(|new| new.windows(4).any(|end| end == b"\r\n\r\n"))
        {
            return Ok(head);
        }
    }
}

/// Whether the head asks for `Upgrade: websocket`; the handshake checks the rest.
fn is_upgrade(head: &[u8]) -> bool {
    head.split(|&byte| byte == b'\n').skip(1).any(|line| {
        let mut parts = line.splitn(2, |&byte| byte == b':');
        parts
            .next()
            .is_some_and(|name| name.trim_ascii().eq_ignore_ascii_case(b"upgrade"))
            && parts
                .next()
                .is_some_and(|value| value.trim_ascii().eq_ignore_ascii_case(b"websocket"))
    })
}

/// The response head and body for a non-upgrade request: an exact bundle
/// path, else 404; `GET` and `HEAD` only.
pub(super) fn respond(head: &[u8]) -> (Vec<u8>, &'static [u8]) {
    let mut request_line = head
        .split(|&byte| byte == b'\r' || byte == b'\n')
        .next()
        .unwrap_or_default()
        .split(|&byte| byte == b' ');
    let method = request_line.next().unwrap_or_default();
    let target = request_line.next().unwrap_or_default();
    let path = target
        .split(|&byte| byte == b'?' || byte == b'#')
        .next()
        .unwrap_or_default();
    let found = BUNDLE.iter().find(|(asset, ..)| asset.as_bytes() == path);
    let plain = "text/plain; charset=utf-8";
    let (status, kind, body): (&str, &str, &'static [u8]) = match (method, found) {
        (b"GET" | b"HEAD", Some(&(_, kind, body))) => ("200 OK", kind, body),
        (b"GET" | b"HEAD", None) => ("404 Not Found", plain, b"not found\n"),
        _ => ("405 Method Not Allowed", plain, b"method not allowed\n"),
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
         Content-Security-Policy: {CSP}\r\nReferrer-Policy: no-referrer\r\n\
         X-Content-Type-Options: nosniff\r\nCache-Control: no-cache\r\n\
         Allow: GET, HEAD\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let body = if method == b"HEAD" { &[] } else { body };
    (response.into_bytes(), body)
}

/// A peer stream whose already-read request head is read again first, so
/// the WebSocket handshake sees the request unchanged.
pub(crate) struct Replayed {
    head: Bytes,
    inner: ServerStream,
}

impl AsyncRead for Replayed {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.head.has_remaining() {
            let replay = this.head.split_to(this.head.len().min(buf.remaining()));
            buf.put_slice(&replay);
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut this.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for Replayed {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().inner).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}
