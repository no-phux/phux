//! What the loop does once the phux server is newer than this program.

use std::collections::HashMap;

use phux_client::contract::codes;
use phux_client::other_major::{Older, older_side};
use serde_json::{Value, json};
use tokio::task::JoinSet;

use super::{InFlight, parse_request, request_key, response_line};
use crate::contracts::tool_content;
use crate::jsonrpc::INTERNAL_ERROR;
use crate::successor::{Installed, Successor, Unavailable};
use crate::tools;

/// A call's key and the response it gets.
type Answer = (String, Value);

/// The newer tool server that answers once it has taken over, and the calls
/// that wait to hear whether it does.
#[derive(Default)]
pub(super) struct Relay {
    successor: Option<Successor>,
    /// Requests it has yet to answer, by key.
    asked: HashMap<String, Value>,
    /// At most one task that looks for it. Never awaited by the loop itself: an
    /// installed phux that hangs must not hold up calls that need none.
    starting: JoinSet<Option<Result<Successor, Unavailable>>>,
    /// Refused calls it will settle, with the refusal each got.
    waiting: Vec<Answer>,
}

/// What [`Relay::next`] has for the client.
pub(super) enum Step {
    /// Lines to pass on.
    Messages(Vec<String>),
    /// Answers for calls that waited, and the notice that the tools changed.
    Settled(Vec<Answer>, Option<Value>),
}

impl Relay {
    /// Send `line` to the successor. `false` when there is none, or when the
    /// line cancels a call this program still runs.
    pub(super) fn pass_on(&mut self, line: &str, in_flight: &InFlight) -> bool {
        let Some(successor) = &self.successor else {
            return false;
        };
        let message = line.trim();
        let request = parse_request(message).ok();
        let cancels = (request.as_ref())
            .filter(|request| request.method == "notifications/cancelled")
            .and_then(|request| request.params.as_ref()?.get("requestId"));
        if cancels.is_some_and(|id| in_flight.pending.contains_key(&request_key(id))) {
            return false;
        }
        if let Some(id) = request.and_then(|request| request.id) {
            self.asked.insert(request_key(&id), id);
        }
        successor.send(message);
        true
    }

    /// The answer for a finished call, or `None` while it waits for one. A
    /// call that failed because the server is newer brings the installed phux
    /// in; [`Self::next`] settles it.
    pub(super) fn settle(
        &mut self,
        key: &str,
        response: Value,
        failure: Option<String>,
        installed: &Installed,
        initialize: Option<&Value>,
    ) -> Option<Value> {
        let newer = |failure: &String| matches!(older_side(failure), Older::Client(_));
        let Some(failure) = failure.filter(newer) else {
            return Some(response);
        };
        if self.successor.is_some() {
            return Some(updated(&response));
        }
        if self.starting.is_empty() {
            let (installed, initialize) = (installed.clone(), initialize.cloned());
            self.starting
                .spawn(async move { installed.take_over(&failure, initialize.as_ref()).await });
        }
        self.waiting.push((key.to_owned(), response));
        None
    }

    /// What to write to the client next. Pending while nothing has taken over.
    /// Cancel safe.
    pub(super) async fn next(&mut self) -> Step {
        let message = async {
            match &mut self.successor {
                Some(successor) => successor.next().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            Some(started) = self.starting.join_next() => {
                return self.started(started.ok().flatten());
            }
            message = message => if let Ok(Some(message)) = message {
                return self.passed_back(message);
            },
        }
        // It ended. This program answers again, and tries it again when the
        // server refuses the next call.
        self.successor = None;
        let lost = self.asked.drain().map(|(_, id)| {
            let why = "the newer phux tool server ended before it answered; try again";
            response_line(&crate::jsonrpc::error(id, INTERNAL_ERROR, why))
        });
        Step::Messages(lost.collect())
    }

    fn passed_back(&mut self, message: String) -> Step {
        if let Ok(answer) = serde_json::from_str::<Value>(&message)
            && answer.get("method").is_none()
        {
            self.asked.remove(&request_key(&answer["id"]));
        }
        Step::Messages(vec![message])
    }

    /// Answer every waiting call the same way. None is repeated here: an
    /// earlier part of it may have been carried out before the server changed.
    fn started(&mut self, found: Option<Result<Successor, Unavailable>>) -> Step {
        let waiting = std::mem::take(&mut self.waiting);
        let answers = |answer: &dyn Fn(&Value) -> Value| {
            (waiting.iter())
                .map(|(key, refusal)| (key.clone(), answer(refusal)))
                .collect()
        };
        match found {
            Some(Ok(successor)) => {
                self.successor = Some(successor);
                Step::Settled(answers(&updated), Some(tools_changed()))
            }
            Some(Err(why)) => Step::Settled(
                answers(&|refusal| failed(refusal, codes::TRANSPORT, &why.message, why.remedy)),
                None,
            ),
            // The refusal was about another host's server: it stands.
            None => Step::Settled(waiting, None),
        }
    }
}

/// The answer to a call the server refused once the new phux answers.
fn updated(refusal: &Value) -> Value {
    let message = "phux was updated while this agent was running; its tools now come from the \
                   new version";
    failed(refusal, codes::UPDATED, message, "call the tool again")
}

/// `refusal`'s call, failed with this instead.
fn failed(refusal: &Value, code: &'static str, message: &str, remedy: &str) -> Value {
    let error = tools::contract_error(code, message, remedy, 1);
    crate::jsonrpc::success(refusal["id"].clone(), tool_content(&error.document(), true))
}

/// The client may list the tools again: the new version's differ.
fn tools_changed() -> Value {
    json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" })
}
