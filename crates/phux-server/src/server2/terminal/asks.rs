//! A person asks a terminal to open a question, or to say a notification, and
//! an agent says which conversation it has.
//!
//! The first two are what a program already does: a title question, and OSC 9
//! or 777.
//! The block's creator declares them, so a block of another kind refuses the
//! call itself.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use phux_agent_session::asked::AskedPayload;
use phux_core::OperationId;
use phux_core::block::Opaque;
use phux_protocol::kinds::Verb;
use phux_protocol::v2::terminal::{
    ASK, ASK_ARGS, Asked, CONVERSATION, CONVERSATION_ARGS, Conversation, NOTIFY, NOTIFY_BODY,
    Notify, SENT,
};
use phux_resource::creator::{
    BlockPort, Call, CallFailed, Effect, MethodSpec, Need, Refused, Repeat,
};
use phux_terminal_api::agent_detect::ProgramNote;

use super::question::{Question, Turn};
use super::{lock, named, no_such_method};

/// Most calls of one terminal that are remembered.
const MOST: usize = 256;
/// Longest name of a conversation, in bytes.
const MOST_NAME: usize = 256;

type Result<T = Opaque> = std::result::Result<T, CallFailed>;

/// What became of each call, so a repeat of one operation is not done twice.
#[derive(Debug, Clone, Default)]
pub(super) struct Calls(Arc<Mutex<VecDeque<Done>>>);

/// What became of one.
pub(super) type Done = (OperationId, Result<()>);

impl Calls {
    /// Go on with those of the server process before.
    pub(super) fn of(done: Vec<Done>) -> Self {
        Self(Arc::new(Mutex::new(done.into())))
    }

    pub(super) fn all(&self) -> Vec<Done> {
        lock(&self.0).iter().cloned().collect()
    }
}

/// The methods, as they are declared. Whoever may bind a pane may report a
/// question or post a note for it, as in 1.x. To say again which conversation
/// it has changes nothing.
pub(super) fn methods() -> Vec<MethodSpec> {
    let method = |name| MethodSpec {
        name: named(name),
        effect: Effect::Write,
        need: Need::of(&[Verb::Bind]),
        drives: false,
        args_schema: None,
        result_schema: None,
        repeat: Repeat::Once,
        timeout_ms: 10_000,
    };
    let conversation = MethodSpec {
        repeat: Repeat::Safe,
        ..method(CONVERSATION)
    };
    vec![method(ASK), method(NOTIFY), conversation]
}

pub(super) fn is_one(call: &Call) -> bool {
    matches!(call.method.as_str(), ASK | NOTIFY)
}

/// Carry out [`ASK`] or [`NOTIFY`]. A repeat of the same operation answers
/// what the first one did.
pub(super) fn answer(
    calls: &Calls,
    question: &Mutex<Question>,
    port: &BlockPort,
    call: &Call,
) -> Result {
    let Some(operation) = call.operation else {
        return Err(Refused::new("it does more than read").into());
    };
    let mut done = lock(&calls.0);
    if let Some((_, result)) = done.iter().find(|(id, _)| *id == operation) {
        return result.clone().map(|()| sent());
    }
    let result = match call.method.as_str() {
        ASK => ask(question, port, call),
        NOTIFY => note(port, call),
        _ => Err(no_such_method(call)),
    };
    if done.len() == MOST {
        done.pop_front();
    }
    done.push_back((operation, result.clone()));
    drop(done);
    result.map(|()| sent())
}

/// Which conversation an agent has, for its next run.
pub(super) fn conversation(call: &Call) -> Result<Conversation> {
    let said: Conversation = read(call, CONVERSATION_ARGS)?;
    let is_name =
        |text: &str| (1..=MOST_NAME).contains(&text.len()) && !text.contains(char::is_control);
    if is_name(&said.provider) && is_name(&said.native_id) {
        return Ok(said);
    }
    Err(Refused::new(format!(
        "both names have 1 to {MOST_NAME} bytes, on one line"
    ))
    .into())
}

fn ask(question: &Mutex<Question>, port: &BlockPort, call: &Call) -> Result<()> {
    let asked = read_ask(call)?;
    let payload = AskedPayload {
        id: asked.id.clone(),
        question: asked.question,
        suggestions: asked.suggestions,
        elapsed_seconds: None,
        resource: None,
    };
    let turn = lock(question)
        .open_named(&asked.id, payload)
        .map_err(Refused::new)?;
    tell(port, &turn);
    Ok(())
}

fn tell(port: &BlockPort, turn: &Turn) {
    if let Some(id) = &turn.withdraw {
        port.withdraw_ask(id);
    }
    if let Some(ask) = &turn.ask {
        port.ask(ask.clone());
    }
}

fn note(port: &BlockPort, call: &Call) -> Result<()> {
    let asked = read_note(call)?;
    let level = asked.level;
    let plain = ProgramNote {
        title: asked.title,
        body: asked.body.unwrap_or_default(),
    };
    let Some((title, body)) = plain.plain() else {
        return Err(Refused::new("the note needs a title").into());
    };
    let body =
        serde_json::to_vec(&Notify { title, body, level }).map_err(|why| CallFailed::Failed {
            why: why.to_string(),
        })?;
    port.event(named(NOTIFY), opaque(NOTIFY_BODY, body));
    Ok(())
}

fn read_ask(call: &Call) -> Result<Asked> {
    read(call, ASK_ARGS)
}

fn read_note(call: &Call) -> Result<Notify> {
    read(call, NOTIFY_BODY)
}

pub(super) fn read<T: serde::de::DeserializeOwned>(call: &Call, format: &str) -> Result<T> {
    if call.args.format.as_ref() != format {
        return Err(Refused::new(format!("its arguments are {format}")).into());
    }
    serde_json::from_slice(&call.args.bytes).map_err(|why| Refused::new(why.to_string()).into())
}

pub(super) fn sent() -> Opaque {
    Opaque {
        format: SENT.into(),
        bytes: Vec::new().into(),
    }
}

fn opaque(format: &str, bytes: Vec<u8>) -> Opaque {
    Opaque {
        format: format.into(),
        bytes: bytes.into(),
    }
}

#[cfg(test)]
mod tests {
    use phux_protocol::kinds::Verb;
    use phux_resource::creator::{Effect, Need};

    use super::{ASK, CONVERSATION, NOTIFY, methods};

    /// As in 1.x, a question, a note and a conversation are for whoever may bind the pane.
    #[test]
    fn only_who_may_bind_asks_or_notifies() {
        let need = Need::of(&[Verb::Bind]);
        for spec in methods() {
            assert!([ASK, NOTIFY, CONVERSATION].contains(&spec.name.as_str()));
            assert_eq!(spec.need, need, "{}", spec.name);
            assert_eq!(spec.effect, Effect::Write, "{}", spec.name);
        }
    }
}
