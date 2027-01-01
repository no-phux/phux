//! Requests to `OpenCode`'s service, and its stream of events.
//!
//! Each request has a connection of its own, and asks for the address and the
//! password of the service anew: it may have started again.

use std::fmt::Write as _;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt as _, Full, Limited};
use hyper::body::Incoming;
use hyper::client::conn::http1;
use hyper::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HOST};
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use thiserror::Error;
use tokio::net::TcpStream;
use tokio::task::spawn_local;
use tokio::time::timeout;

use super::message::name;
use crate::service::{NotFound, Service};

/// How long one request may take.
const ANSWERS_WITHIN: Duration = Duration::from_secs(10);
/// How long nothing may come from the stream. It says that it lives every 10 s.
const SILENT_FOR: Duration = Duration::from_secs(35);
/// Most bytes of an answer. A picture that somebody showed the agent is in it.
const MAX_ANSWER_BYTES: usize = 32 * 1024 * 1024;
/// Most bytes of an event. One that is larger says only that it was there.
const MAX_EVENT_BYTES: usize = 4 * 1024 * 1024;

/// Why there is no answer. It says why to a person.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(super) enum Failed {
    /// The request was not sent.
    #[error("{0}")]
    NotSent(NotFound),
    #[error("OpenCode's background service does not answer")]
    NotReached,
    /// It was sent, and what became of it is not known.
    #[error("the connection to OpenCode ended")]
    Lost,
    /// The answer is larger than phux takes.
    #[error("OpenCode's answer is too large")]
    TooLarge,
    /// The service says no.
    #[error("{why}")]
    Refused { status: StatusCode, why: String },
    /// It says something that this does not understand.
    #[error("phux does not understand this OpenCode")]
    Unreadable,
}

impl Failed {
    /// Whether what was asked may have been done nevertheless.
    pub(super) fn may_have_worked(&self) -> bool {
        match self {
            Self::NotSent(_) | Self::NotReached => false,
            Self::Lost | Self::TooLarge | Self::Unreadable => true,
            Self::Refused { status, .. } => status.is_server_error(),
        }
    }

    /// Whether asking again gives the same. With another password it may not.
    pub(super) fn is_final(&self) -> bool {
        matches!(self, Self::Refused { status, .. }
            if status.is_client_error() && *status != StatusCode::UNAUTHORIZED)
    }
}

/// What the service says when it says no.
#[derive(Deserialize)]
struct Wrong {
    message: String,
}

/// `OpenCode`'s service.
#[derive(Debug, Clone)]
pub(super) struct Http(Service);

impl Http {
    pub(super) const fn new(service: Service) -> Self {
        Self(service)
    }

    /// Ask for something, below `/api`.
    pub(super) async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, Failed> {
        let answer = self.ask(Method::GET, path, None).await?;
        serde_json::from_slice(&answer).map_err(|_| Failed::Unreadable)
    }

    /// Do something, below `/api`.
    pub(super) async fn post(&self, path: &str, body: Option<&Value>) -> Result<Bytes, Failed> {
        self.ask(Method::POST, path, body).await
    }

    /// Remove something, below `/api`.
    pub(super) async fn delete(&self, path: &str) -> Result<(), Failed> {
        self.ask(Method::DELETE, path, None).await.map(drop)
    }

    async fn ask(&self, how: Method, path: &str, body: Option<&Value>) -> Result<Bytes, Failed> {
        let asked = async {
            let answer = self.send(how, path, body).await?;
            let status = answer.status();
            let body = Limited::new(answer.into_body(), MAX_ANSWER_BYTES).collect();
            let body = body.await.map_err(|error| {
                let large = error.is::<http_body_util::LengthLimitError>();
                if large {
                    Failed::TooLarge
                } else {
                    Failed::Lost
                }
            })?;
            let body = body.to_bytes();
            if status.is_success() {
                return Ok(body);
            }
            Err(refusal(status, &body))
        };
        timeout(ANSWERS_WITHIN, asked)
            .await
            .unwrap_or(Err(Failed::Lost))
    }

    async fn send(
        &self,
        how: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Response<Incoming>, Failed> {
        let found = self.0.find().map_err(Failed::NotSent)?;
        let stream = TcpStream::connect(found.addresses.as_slice()).await;
        let stream = TokioIo::new(stream.map_err(|_| Failed::NotReached)?);
        let (mut sender, connection) = http1::handshake(stream)
            .await
            .map_err(|_| Failed::NotReached)?;
        // It ends when the answer is read or dropped.
        spawn_local(connection);
        let body = body.map_or_default(Value::to_string);
        let mut request = Request::builder()
            .method(how)
            .uri(format!("/api{path}"))
            .header(HOST, found.host)
            .header(ACCEPT, "application/json, text/event-stream")
            .header(CONTENT_TYPE, "application/json");
        if let Some(lets_in) = found.lets_in {
            request = request.header(AUTHORIZATION, lets_in);
        }
        let request = request.body(Full::new(Bytes::from(body)));
        let request = request.map_err(|_| Failed::Unreadable)?;
        sender.send_request(request).await.map_err(|_| Failed::Lost)
    }

    /// Listen to all that happens there.
    pub(super) async fn events(&self) -> Result<Events, Failed> {
        let opened = timeout(ANSWERS_WITHIN, self.send(Method::GET, "/event", None)).await;
        let answer = opened.unwrap_or(Err(Failed::Lost))?;
        if !answer.status().is_success() {
            return Err(refusal(answer.status(), b""));
        }
        Ok(Events {
            body: answer.into_body(),
            lines: Lines::default(),
        })
    }
}

fn refusal(status: StatusCode, body: &[u8]) -> Failed {
    let wrong = serde_json::from_slice::<Wrong>(body).ok();
    let why = match (status, wrong) {
        (StatusCode::UNAUTHORIZED, _) => "OpenCode does not take phux's password".to_owned(),
        (_, Some(wrong)) => name(&wrong.message),
        (status, None) => format!("OpenCode answers {}", status.as_u16()),
    };
    Failed::Refused { status, why }
}

/// `text` as one part of a path.
pub(super) fn segment(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-') {
            out.push(byte.into());
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// What the stream says.
#[derive(Debug)]
pub(super) struct Events {
    body: Incoming,
    lines: Lines,
}

/// One event.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Said {
    /// As JSON.
    Event(Vec<u8>),
    /// It was too large to be read.
    Large,
}

impl Events {
    /// The next, or `None` when the stream ended.
    pub(super) async fn next(&mut self) -> Option<Said> {
        loop {
            if let Some(said) = self.lines.next() {
                return Some(said);
            }
            let frame = timeout(SILENT_FOR, self.body.frame()).await.ok()??.ok()?;
            if let Some(data) = frame.data_ref() {
                self.lines.push(data);
            }
        }
    }
}

/// Cuts the stream into its lines. `OpenCode` writes each event into one.
#[derive(Debug, Default)]
struct Lines {
    came: Vec<u8>,
    /// How much of it was looked through, without an end of a line.
    seen: usize,
    /// The line is too large, and what comes of it is left out.
    large: bool,
}

impl Lines {
    fn push(&mut self, data: &[u8]) {
        self.came.extend_from_slice(data);
    }

    fn next(&mut self) -> Option<Said> {
        loop {
            let more = self
                .came
                .iter()
                .skip(self.seen)
                .position(|byte| *byte == b'\n');
            let Some(more) = more else {
                self.seen = self.came.len();
                if self.seen > MAX_EVENT_BYTES {
                    self.large = true;
                    self.came.clear();
                    self.seen = 0;
                }
                return None;
            };
            let rest = self.came.split_off(self.seen + more + 1);
            let mut line = std::mem::replace(&mut self.came, rest);
            self.seen = 0;
            if std::mem::take(&mut self.large) {
                return Some(Said::Large);
            }
            let end = line.trim_ascii_end().len();
            line.truncate(end);
            if line.starts_with(b"data:") {
                line.drain(..b"data:".len());
                return Some(Said::Event(line));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events(lines: &mut Lines) -> Vec<Said> {
        std::iter::from_fn(|| lines.next()).collect()
    }

    #[test]
    fn events_come_whole_however_they_are_cut() {
        let text = b": heartbeat\n\ndata: {\"a\":1}\r\n\r\nevent: x\ndata:{}\n\ndata: {\"b\"";
        let all = [
            Said::Event(b" {\"a\":1}".to_vec()),
            Said::Event(b"{}".to_vec()),
        ];
        for at in 0..text.len() {
            let mut lines = Lines::default();
            let (left, right) = text.split_at(at);
            lines.push(left);
            let mut said = events(&mut lines);
            lines.push(right);
            said.extend(events(&mut lines));
            assert_eq!(said, all, "{at}");
        }
    }

    #[test]
    fn one_that_is_too_large_is_left_out() {
        let mut lines = Lines::default();
        lines.push(b"data: ");
        for _ in 0..3 {
            lines.push(&vec![b'x'; MAX_EVENT_BYTES / 2]);
            assert_eq!(events(&mut lines), []);
        }
        lines.push(b"\n\ndata: {}\n");
        let said = [Said::Large, Said::Event(b" {}".to_vec())];
        assert_eq!(events(&mut lines), said);
        assert!(lines.came.capacity() <= 2 * MAX_EVENT_BYTES);
    }

    #[test]
    fn a_name_stays_one_part_of_a_path() {
        assert_eq!(segment("ses_aZ-1"), "ses_aZ-1");
        assert_eq!(segment("../a?b é"), "%2E%2E%2Fa%3Fb%20%C3%A9");
    }
}
