//! What is done in `OpenCode` for a talk: saying something, stopping it and
//! answering what it asks.

use std::rc::Rc;
use std::time::Duration;

use bytes::Bytes;
use hyper::StatusCode;
use phux_core::OperationId;
use phux_protocol::v2::talk::MAX_TELL_BYTES;
use phux_resource::creator::{AnswerVerdict, AskId, CallFailed, Reply};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep, timeout, timeout_at};

use super::Shared;
use super::asks::Sent;
use super::http::{Failed, Http, segment};
use super::permission::Permission;
use super::read::Data;
use crate::{News, Work};

/// How long something is tried. phux's server waits 10 s for a method.
const TRIES_FOR: Duration = Duration::from_secs(8);
/// How long to wait before it is tried again.
pub(super) const PAUSE: Duration = Duration::from_millis(250);

/// Do what comes, each beside the others, until nobody asks for more or listens
/// any more. What came by then is done.
pub(super) async fn serve(
    mut works: mpsc::Receiver<Work>,
    news: &mpsc::Sender<News>,
    shared: &Rc<Shared>,
) {
    let mut doing = JoinSet::new();
    loop {
        tokio::select! {
            work = works.recv() => match work {
                Some(work) => {
                    doing.spawn_local(work.run(Rc::clone(shared)));
                }
                None => break,
            },
            () = news.closed(), if !works.is_closed() => works.close(),
            Some(_) = doing.join_next() => {}
        }
    }
    while doing.join_next().await.is_some() {}
}

impl Work {
    async fn run(self, shared: Rc<Shared>) {
        // Who does not wait for an answer any more gets none.
        match self {
            Self::Tell {
                operation,
                text,
                done,
            } => drop(done.send(shared.tell(operation, &text).await)),
            Self::Stop { done } => {
                let unknown = Err(CallFailed::Unknown {
                    why: Failed::Lost.to_string(),
                });
                let stopped = timeout(TRIES_FOR, shared.stop()).await;
                drop(done.send(stopped.unwrap_or(unknown)));
            }
            Self::Answer { ask, reply, done } => {
                drop(done.send(shared.answer(&ask, &reply).await));
            }
        }
    }
}

/// What `OpenCode` has under the name of a message.
#[derive(Deserialize)]
struct Told {
    payload: Payload,
}

#[derive(Deserialize)]
struct Payload {
    text: String,
}

#[derive(Deserialize)]
struct Interrupted {
    interrupted: bool,
}

/// How long something is tried, and whether anybody knows that it did nothing
/// so far.
pub(super) struct Tries {
    until: Instant,
    is_known: bool,
}

impl Tries {
    /// Try it until it is done or refused, or it is too late. It has to be
    /// something that is done once however often it is asked.
    pub(super) async fn post(
        &mut self,
        http: &Http,
        path: &str,
        body: &Value,
    ) -> Result<Bytes, Failed> {
        loop {
            let done = timeout_at(self.until, http.post(path, Some(body))).await;
            let failed = match done.unwrap_or(Err(Failed::Lost)) {
                Ok(answer) => return Ok(answer),
                Err(failed) => failed,
            };
            self.is_known &= !failed.may_have_worked();
            if failed.is_final() || Instant::now() + PAUSE >= self.until {
                return Err(failed);
            }
            sleep(PAUSE).await;
        }
    }
}

impl Shared {
    /// It has a name of its own, so `OpenCode` takes it once however often it is
    /// said.
    async fn tell(&self, operation: OperationId, text: &str) -> Result<String, CallFailed> {
        self.may_do()?;
        if text.trim().is_empty() {
            return refused("there is nothing to say");
        }
        if text.len() > MAX_TELL_BYTES {
            return refused("the message is too long");
        }
        let id = entry_id(operation);
        let path = format!("/session/{}/prompt", segment(&self.root));
        let body = json!({ "id": id, "text": text });
        let mut tries = Tries {
            until: Instant::now() + TRIES_FOR,
            is_known: true,
        };
        // One after the other, so that they arrive in their order.
        let Ok(_turn) = timeout_at(tries.until, self.speaks.lock()).await else {
            return refused(&Failed::NotReached.to_string());
        };
        let said = match self.begin(&mut tries).await {
            Ok(()) => tries.post(&self.http, &path, &body).await,
            Err(failed) => Err(failed),
        };
        let failed = match said {
            Ok(answer) => {
                self.has_begun();
                return told(&answer, id, text);
            }
            Err(failed) => failed,
        };
        let why = failed.to_string();
        if failed.is_final() {
            // What is refused leaves nothing behind.
            if let Ok(Err(why)) = timeout_at(tries.until, self.undo()).await {
                tracing::debug!(%why, "a session without a message is left");
            }
            return refused(&why);
        }
        Err(if tries.is_known {
            CallFailed::Refused { why }
        } else {
            CallFailed::Unknown { why }
        })
    }

    /// Stop every one of its agents that works. What waits is taken up then, as
    /// `OpenCode`'s own terminal program has it.
    async fn stop(&self) -> Result<bool, CallFailed> {
        self.may_do()?;
        let active = self.active().await;
        let active = active.map_err(|failed| CallFailed::Refused {
            why: failed.to_string(),
        })?;
        let mut stopped = self.reject_all(&active).await;
        for session in active {
            let path = format!("/session/{}/interrupt?resume=true", segment(&session));
            match self.http.post(&path, None).await {
                Ok(answer) => {
                    let answer = serde_json::from_slice::<Interrupted>(&answer);
                    stopped |= answer.is_ok_and(|answer| answer.interrupted);
                }
                // One that was deleted works no more.
                Err(Failed::Refused { status, .. }) if status == StatusCode::NOT_FOUND => {}
                Err(failed) => {
                    let why = failed.to_string();
                    return Err(if failed.may_have_worked() {
                        CallFailed::Unknown { why }
                    } else {
                        CallFailed::Failed { why }
                    });
                }
            }
        }
        Ok(stopped)
    }

    /// Say no to what it asks to do. `OpenCode` forgets a permission when its
    /// agent is stopped and tells nobody, so its terminal program would go on
    /// asking. Whether there was one.
    async fn reject_all(&self, active: &[String]) -> bool {
        let mut asked = self.asks.borrow().rejections();
        // Nobody may have read them yet, or not since the connection was lost.
        for session in active {
            let open = self.permissions(session).await.unwrap_or_default();
            for rejection in open.iter().map(Permission::rejection) {
                if !asked.contains(&rejection) {
                    asked.push(rejection);
                }
            }
        }
        let mut rejected = false;
        for Sent { path, body } in asked {
            let path = path.map(|part| segment(&part)).join("/");
            // One that is over needs no answer, and the stop comes in any case.
            rejected |= self
                .http
                .post(&format!("/{path}"), Some(&body))
                .await
                .is_ok();
        }
        rejected
    }

    async fn answer(&self, id: &AskId, reply: &Reply) -> AnswerVerdict {
        let asked = self.asks.borrow().get(id);
        let Some(asked) = asked else {
            return AnswerVerdict::TooLate;
        };
        let sent = match asked.sent(reply) {
            Ok(sent) => sent,
            Err(why) => return AnswerVerdict::Refused { why },
        };
        let path = sent.path.map(|part| segment(&part)).join("/");
        let verdict = match self.http.post(&format!("/{path}"), Some(&sent.body)).await {
            Ok(_) => AnswerVerdict::Taken,
            Err(Failed::Refused {
                status: StatusCode::NOT_FOUND | StatusCode::CONFLICT,
                ..
            }) => AnswerVerdict::TooLate,
            Err(failed) if failed.may_have_worked() => AnswerVerdict::Unknown,
            Err(failed) => AnswerVerdict::Refused {
                why: failed.to_string(),
            },
        };
        if matches!(verdict, AnswerVerdict::Taken | AnswerVerdict::TooLate) {
            self.asks.borrow_mut().remove(id.as_str());
            self.answered.notify_one();
        }
        verdict
    }

    fn may_do(&self) -> Result<(), CallFailed> {
        self.refused
            .borrow()
            .as_ref()
            .map_or(Ok(()), |why| refused(why))
    }
}

fn refused<T>(why: &str) -> Result<T, CallFailed> {
    let why = why.to_owned();
    Err(CallFailed::Refused { why })
}

/// The name of a message that `operation` says.
fn entry_id(operation: OperationId) -> String {
    let number = u128::from_be_bytes(*operation.as_bytes());
    format!("msg_{number:032x}")
}

/// Whether what `OpenCode` has is what was said.
fn told(answer: &[u8], id: String, text: &str) -> Result<String, CallFailed> {
    match serde_json::from_slice::<Data<Told>>(answer) {
        Ok(told) if told.data.payload.text == text => Ok(id),
        Ok(_) => refused("OpenCode has another message of this name"),
        Err(_) => Err(CallFailed::Unknown {
            why: Failed::Unreadable.to_string(),
        }),
    }
}
