//! The door on 127.0.0.1: the page's files for whoever asks, and phux for the
//! page that knows the secret.
//!
//! Every user of this computer, and every web page that is open on it, can
//! connect here. So a request has to name this door as its host, which keeps
//! out a foreign name that leads here; phux itself takes the secret and this
//! door's own origin as well.

use std::io::{self, Cursor};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures_util::{Sink, SinkExt as _, Stream, StreamExt as _};
use phux_protocol::wire::frame::MAX_FRAME_LEN;
use phux_protocol::wire::framing::{LENGTH_PREFIX_LEN, check_frame, frame_buffer};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream, UnixStream};
use tokio::sync::{Semaphore, watch};
use tokio::time::{sleep, timeout};
use tokio_tungstenite::accept_hdr_async_with_config;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::{HeaderMap, HeaderValue, StatusCode, header};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, WebSocketConfig};
use tokio_tungstenite::tungstenite::{Error, Message};

use super::browser::Browser;
use super::page::Page;

/// How long a request may take to be said.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long a page may take to hear why it was closed.
const GOODBYE: Duration = Duration::from_secs(1);
const LONGEST_HEAD: usize = 16 * 1024;
/// How many connections at once. A browser opens six for a page.
const MOST: usize = 32;
const PROTOCOL: &str = "phux.v1";
/// Another page is open now. `link.ts` knows it, and does not come back by
/// itself.
const REPLACED: u16 = 4001;

pub(super) struct Door {
    socket: PathBuf,
    /// `127.0.0.1:PORT`.
    host: String,
    secret: String,
    page: Page,
    browser: Mutex<Option<Browser>>,
    /// The number of the page that is shown. Every page has a higher one than
    /// those before it.
    shown: watch::Sender<u64>,
}

impl Door {
    pub(super) fn new(
        socket: PathBuf,
        host: String,
        secret: String,
        page: Page,
        browser: Option<Browser>,
    ) -> Arc<Self> {
        Arc::new(Self {
            socket,
            host,
            secret,
            page,
            browser: Mutex::new(browser),
            shown: watch::Sender::new(0),
        })
    }

    /// Serve until listening fails for good.
    pub(super) async fn serve(self: Arc<Self>, listener: TcpListener) -> io::Error {
        let room = Arc::new(Semaphore::new(MOST));
        loop {
            let tcp = match listener.accept().await {
                Ok((tcp, _)) => tcp,
                Err(why) if why.kind() == io::ErrorKind::InvalidInput => return why,
                // It was gone before it was met, or there are too many files open.
                Err(_) => {
                    sleep(Duration::from_millis(100)).await;
                    continue;
                }
            };
            let Ok(place) = Arc::clone(&room).try_acquire_owned() else {
                continue;
            };
            let door = Arc::clone(&self);
            tokio::spawn(async move {
                // Whatever went wrong went wrong for that page alone.
                let _ = door.meet(tcp).await;
                drop(place);
            });
        }
    }

    async fn meet(&self, mut tcp: TcpStream) -> io::Result<()> {
        // A letter must not wait for the answer to the one before it.
        tcp.set_nodelay(true)?;
        let head = timeout(PATIENCE, head(&mut tcp)).await??;
        let answer = match Asked::read(&head) {
            None => nothing(StatusCode::BAD_REQUEST),
            Some(asked) if asked.host != self.host => nothing(StatusCode::MISDIRECTED_REQUEST),
            Some(asked) if asked.path == "/ws" => return self.show(tcp, head).await,
            Some(asked) => self.file(asked.path),
        };
        timeout(PATIENCE, async {
            tcp.write_all(&answer).await?;
            tcp.shutdown().await
        })
        .await?
    }

    fn file(&self, path: &str) -> Vec<u8> {
        let Some(file) = self.page.file(path) else {
            return nothing(StatusCode::NOT_FOUND);
        };
        let packed = if file.is_packed {
            "Content-Encoding: gzip\r\n"
        } else {
            ""
        };
        let more = format!("Content-Type: {}\r\n{packed}", file.kind);
        answer(StatusCode::OK, &more, &file.bytes)
    }

    /// Show phux to a page that knows the secret, until it leaves, the server
    /// ends it, or another page comes.
    async fn show(&self, tcp: TcpStream, head: Vec<u8>) -> io::Result<()> {
        let (hears, says) = tcp.into_split();
        let stream = tokio::io::join(Cursor::new(head).chain(hears), says);
        #[allow(
            clippy::result_large_err,
            reason = "tungstenite fixes the type of a refusal"
        )]
        let admits = |request: &Request, mut response: Response| {
            if !self.admits(request.headers()) {
                let mut no = ErrorResponse::new(None);
                *no.status_mut() = StatusCode::FORBIDDEN;
                return Err(no);
            }
            // The secret is never said back.
            let protocol = HeaderValue::from_static(PROTOCOL);
            let headers = response.headers_mut();
            headers.insert(header::SEC_WEBSOCKET_PROTOCOL, protocol);
            Ok(response)
        };
        let most = LENGTH_PREFIX_LEN + MAX_FRAME_LEN as usize;
        let config = WebSocketConfig::default()
            .max_message_size(Some(most))
            .max_frame_size(Some(most));
        let shaken = accept_hdr_async_with_config(stream, admits, Some(config));
        let page = timeout(PATIENCE, shaken).await?.map_err(io::Error::other)?;

        let mine = self.next();
        let mut shown = self.shown.subscribe();
        let another = async move {
            // It cannot fail while this door stands.
            let _ = shown.wait_for(|number| *number > mine).await;
        };
        let (mut to_page, mut from_page) = page.split();
        let (code, why) = tokio::select! {
            () = another => {
                info!("another page was opened, which closed the one before it");
                (CloseCode::from(REPLACED), "another page is open")
            }
            () = self.carry(&mut to_page, &mut from_page) => (CloseCode::Away, ""),
        };
        let close = CloseFrame {
            code,
            reason: why.into(),
        };
        let _ = timeout(GOODBYE, async {
            to_page.send(Message::Close(Some(close))).await?;
            // What was not read would turn the end into a reset, and the page
            // would not learn why.
            while let Some(Ok(_)) = from_page.next().await {}
            Ok::<_, Error>(())
        })
        .await;
        Ok(())
    }

    /// The number of the page that came now. Those before it end.
    fn next(&self) -> u64 {
        // The file with the address has done its work.
        let mut browser = self.browser.lock().unwrap_or_else(PoisonError::into_inner);
        drop(browser.take());
        let mut mine = 0;
        self.shown.send_modify(|number| {
            *number += 1;
            mine = *number;
        });
        mine
    }

    /// Carry frames both ways until one side ends.
    async fn carry(
        &self,
        to_page: &mut (impl Sink<Message, Error = Error> + Unpin),
        from_page: &mut (impl Stream<Item = Result<Message, Error>> + Unpin),
    ) {
        let Ok(server) = UnixStream::connect(&self.socket).await else {
            return;
        };
        let (from_server, to_server) = server.into_split();
        tokio::select! {
            _ = shows(from_server, to_page) => {}
            _ = types(from_page, to_server) => {}
        }
    }

    /// Whether these are from a page of this door that knows the secret.
    fn admits(&self, headers: &HeaderMap) -> bool {
        let mut origins = headers.get_all(header::ORIGIN).iter();
        let is_ours = |origin: &HeaderValue| {
            let origin = origin.as_bytes().strip_prefix(b"http://");
            origin == Some(self.host.as_bytes())
        };
        if !origins.next().is_some_and(is_ours) || origins.next().is_some() {
            return false;
        }
        let said = headers.get_all(header::SEC_WEBSOCKET_PROTOCOL).iter();
        let said: Vec<&str> = said
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(',').map(str::trim))
            .collect();
        let knows = |one: &&str| {
            let secret = one.strip_prefix("phux.bearer.");
            secret.is_some_and(|secret| is_same(secret.as_bytes(), self.secret.as_bytes()))
        };
        said.contains(&PROTOCOL) && said.iter().any(knows)
    }
}

/// How long this takes says nothing about where they differ.
fn is_same(one: &[u8], other: &[u8]) -> bool {
    let differs = |all, (a, b): (&u8, &u8)| all | (a ^ b);
    one.len() == other.len() && std::hint::black_box(one.iter().zip(other).fold(0, differs)) == 0
}

/// One frame, one message.
async fn shows(
    mut from: OwnedReadHalf,
    to: &mut (impl Sink<Message, Error = Error> + Unpin),
) -> Result<(), Error> {
    loop {
        let mut length = [0; LENGTH_PREFIX_LEN];
        from.read_exact(&mut length).await?;
        let mut frame = frame_buffer(length).map_err(io::Error::other)?;
        from.read_exact(&mut frame[LENGTH_PREFIX_LEN..]).await?;
        to.send(Message::Binary(frame.freeze())).await?;
    }
}

async fn types(
    from: &mut (impl Stream<Item = Result<Message, Error>> + Unpin),
    mut to: OwnedWriteHalf,
) -> Result<(), Error> {
    while let Some(said) = from.next().await {
        match said? {
            Message::Binary(frame) => {
                check_frame(&frame).map_err(io::Error::other)?;
                to.write_all(&frame).await?;
            }
            Message::Ping(_) | Message::Pong(_) => {}
            Message::Text(_) | Message::Close(_) | Message::Frame(_) => break,
        }
    }
    Ok(())
}

/// A request up to its empty line, and what came with it.
async fn head(from: &mut (impl AsyncRead + AsyncWrite + Unpin)) -> io::Result<Vec<u8>> {
    let mut head = Vec::with_capacity(1024);
    while !head.windows(4).any(|end| end == b"\r\n\r\n") {
        if head.len() > LONGEST_HEAD || from.read_buf(&mut head).await? == 0 {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    Ok(head)
}

/// What a request is for.
#[derive(Debug, PartialEq, Eq)]
struct Asked<'a> {
    path: &'a str,
    host: &'a str,
}

impl<'a> Asked<'a> {
    fn read(head: &'a [u8]) -> Option<Self> {
        let end = head.windows(4).position(|end| end == b"\r\n\r\n")?;
        let mut lines = str::from_utf8(&head[..end]).ok()?.split("\r\n");
        let target = lines.next()?.strip_prefix("GET ")?;
        let target = target.strip_suffix(" HTTP/1.1")?;
        let path = target.split_once('?').map_or(target, |(path, _)| path);
        let mut hosts = lines.filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("host").then(|| value.trim())
        });
        let host = hosts.next()?;
        hosts.next().is_none().then_some(Self { path, host })
    }
}

fn nothing(status: StatusCode) -> Vec<u8> {
    answer(status, "", b"")
}

fn answer(status: StatusCode, more: &str, body: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "HTTP/1.1 {status}\r\n{more}Content-Length: {}\r\n\
         Connection: close\r\n\
         Cache-Control: no-store\r\n\
         Content-Security-Policy: frame-ancestors 'none'\r\n\
         Cross-Origin-Opener-Policy: same-origin\r\n\
         Cross-Origin-Resource-Policy: same-origin\r\n\
         Referrer-Policy: no-referrer\r\n\
         X-Content-Type-Options: nosniff\r\n\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out
}

#[cfg(test)]
mod tests;
