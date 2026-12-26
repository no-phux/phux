//! Many calls on one connection, each with an answer of its own.
//!
//! None is ever sent again. When the connection is over, so are they.

use std::collections::BTreeMap;

use bytes::Bytes;
use phux_client::blocks::{Link, LinkError};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{BlockCall, BlockRead, FromClient};
use phux_protocol::v2::host::JSON;
use phux_protocol::v2::server::ToClient;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

/// Why there is no answer.
#[derive(Debug)]
pub(super) enum Failed {
    /// The connection is over. That is said once, for all of them.
    Lost,
    Refused(String),
}

impl Failed {
    pub(super) fn nonsense(what: impl std::fmt::Display) -> Self {
        Self::Refused(format!("the server does not make sense: {what}"))
    }
}

type Result<T> = std::result::Result<T, Failed>;

struct Ask {
    method: &'static str,
    args: wire::Opaque,
    does: Does,
    answer: oneshot::Sender<Result<Bytes>>,
}

#[derive(Clone, Copy)]
enum Does {
    Read,
    Write,
}

/// Where to ask. A clone asks on the same connection.
#[derive(Clone)]
pub(super) struct Calls(mpsc::UnboundedSender<Ask>);

/// An answer that is still to come. What was asked was sent already.
pub(super) struct Answer(oneshot::Receiver<Result<Bytes>>);

impl Answer {
    pub(super) async fn bytes(self) -> Result<Bytes> {
        self.0.await.unwrap_or(Err(Failed::Lost))
    }

    pub(super) async fn get<T: DeserializeOwned>(self) -> Result<T> {
        let bytes = self.bytes().await?;
        serde_json::from_slice(&bytes).map_err(Failed::nonsense)
    }
}

impl Calls {
    /// Ask on `link` from now on, and say in the end why that is over.
    pub(super) fn over(link: Link) -> (Self, JoinHandle<LinkError>) {
        let (asks, asked) = mpsc::unbounded_channel();
        (Self(asks), tokio::spawn(carry_out(link, asked)))
    }

    pub(super) fn read(&self, method: &'static str, args: &impl Serialize) -> Answer {
        self.ask(method, json(args), Does::Read)
    }

    pub(super) fn call(&self, method: &'static str, args: &impl Serialize) -> Answer {
        self.ask(method, json(args), Does::Write)
    }

    pub(super) fn call_with(&self, method: &'static str, args: wire::Opaque) -> Answer {
        self.ask(method, args, Does::Write)
    }

    fn ask(&self, method: &'static str, args: wire::Opaque, does: Does) -> Answer {
        let (answer, comes) = oneshot::channel();
        // Without a connection the answer is lost, which says it.
        drop(self.0.send(Ask {
            method,
            args,
            does,
            answer,
        }));
        Answer(comes)
    }
}

fn json(args: &impl Serialize) -> wire::Opaque {
    // What can't be written is refused by the server.
    wire::Opaque::new(JSON, serde_json::to_vec(args).unwrap_or_default())
}

async fn carry_out(mut link: Link, mut asked: mpsc::UnboundedReceiver<Ask>) -> LinkError {
    let mut waiting = BTreeMap::new();
    loop {
        tokio::select! {
            ask = asked.recv() => {
                let Some(ask) = ask else {
                    return LinkError::Over(None);
                };
                let request_id = link.number();
                let message = message(request_id, ask.method, ask.args, ask.does);
                waiting.insert(request_id, ask.answer);
                if let Err(why) = link.send(message).await {
                    return why;
                }
            }
            said = link.next() => {
                let (request_id, answer) = match said {
                    Ok(ToClient::BlockResult(said)) => {
                        (Some(said.request_id), Ok(said.result.bytes))
                    }
                    Ok(ToClient::Failed(no)) => {
                        (no.request_id, Err(Failed::Refused(no.message)))
                    }
                    Ok(_) => continue,
                    Err(why) => return why,
                };
                let answers = request_id.and_then(|id| waiting.remove(&id));
                if let Some(answers) = answers {
                    // Whoever asked may have stopped waiting.
                    drop(answers.send(answer));
                }
            }
        }
    }
}

fn message(request_id: u32, method: &str, args: wire::Opaque, does: Does) -> FromClient {
    let to = Box::new(wire::Target::Host);
    let method = method.to_owned();
    match does {
        Does::Read => BlockRead {
            request_id,
            caller: None,
            to,
            method,
            args,
            asked_by: None,
        }
        .into(),
        Does::Write => BlockCall {
            request_id,
            caller: None,
            to,
            method,
            args,
            operation: wire::OperationId::from_bytes(*uuid::Uuid::new_v4().as_bytes()),
            confirm: None,
            within_ms: None,
            asked_by: None,
        }
        .into(),
    }
}
