//! A person asks a terminal to open a question, or to say a notification.
//!
//! Both are what a program already does: a title question, and OSC 9 or 777.
//! The block's creator declares them, so a block of another kind refuses the
//! call itself.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use phux_agent_session::asked::AskedPayload;
use phux_core::OperationId;
use phux_core::block::Opaque;
use phux_core::process::AgentInFront;
use phux_protocol::kinds::Verb;
use phux_protocol::v2::terminal::{
    ANSWER, ANSWER_ARGS, ASK, ASK_ARGS, AskRef, Asked, NOTIFY, NOTIFY_BODY, Notify, SENT, UNASK,
};
use phux_resource::creator::{
    BlockPort, Call, CallFailed, Effect, MethodSpec, Need, Refused, Repeat,
};
use phux_terminal_api::agent_detect::ProgramNote;
use serde::Serialize;

use super::question::{By, Question, Turn};
use super::{lock, named, no_such_method};

/// Most calls of one terminal that are remembered.
const MOST: usize = 256;

type Result<T = Opaque> = std::result::Result<T, CallFailed>;

/// An agent that shows a dialog of its own, for which one of its hooks asks.
#[derive(Debug, Clone, Copy)]
pub(super) struct Dialog {
    /// The agent that has the terminal, if one has.
    pub(super) agent: Option<AgentInFront>,
    /// It is known to wait already.
    pub(super) waits: bool,
}

/// What became of each call, so a repeat of one operation is not done twice.
#[derive(Debug, Clone, Default)]
pub(super) struct Calls(Arc<Mutex<VecDeque<Done>>>);

/// What became of one, and the question it asked.
pub(super) type Done = (OperationId, Result<Option<AskRef>>);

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
/// question or post a note for it, as in 1.x, and read the answer.
pub(super) fn methods() -> Vec<MethodSpec> {
    let method = |name| MethodSpec {
        name: named(name),
        effect: if name == ANSWER {
            Effect::Read
        } else {
            Effect::Write
        },
        need: Need::of(&[Verb::Bind]),
        drives: false,
        args_schema: None,
        result_schema: None,
        repeat: Repeat::Once,
        timeout_ms: 10_000,
    };
    [ASK, ANSWER, UNASK, NOTIFY].map(method).into()
}

pub(super) fn is_one(call: &Call) -> bool {
    matches!(call.method.as_str(), ASK | ANSWER | UNASK | NOTIFY)
}

/// Whether a hook asks for the agent there.
pub(super) fn is_for_program(call: &Call) -> bool {
    call.method.as_str() == ASK && read_ask(call).is_ok_and(|asked| asked.for_program)
}

/// Carry out one of the [`methods`]. A repeat of the same operation answers
/// what the first one did.
pub(super) fn answer(
    calls: &Calls,
    question: &Mutex<Question>,
    port: &BlockPort,
    call: &Call,
    dialog: Dialog,
) -> Result {
    if call.method.as_str() == ANSWER {
        // Never remembered as a call is, since it may hold a secret.
        let state = lock(question).state_of(&read(call, ANSWER_ARGS)?);
        let state = state.ok_or_else(|| Refused::new("no such question is known here"))?;
        return json(&state);
    }
    let Some(operation) = call.operation else {
        return Err(Refused::new("it does more than read").into());
    };
    let mut done = lock(&calls.0);
    if let Some((_, result)) = done.iter().find(|(id, _)| *id == operation) {
        return said(result.clone()?.as_ref());
    }
    let result = match call.method.as_str() {
        ASK => ask(question, port, call, dialog).map(Some),
        UNASK => read(call, ANSWER_ARGS).map(|of| {
            let over = lock(question).take_back(&of);
            if let Some(id) = over {
                port.withdraw_ask(&id);
            }
            None
        }),
        NOTIFY => note(port, call).map(|()| None),
        _ => Err(no_such_method(call)),
    };
    if done.len() == MOST {
        done.pop_front();
    }
    done.push_back((operation, result.clone()));
    drop(done);
    said(result?.as_ref())
}

fn said(asked: Option<&AskRef>) -> Result {
    asked.map_or_else(|| Ok(sent()), json)
}

fn json(answer: &impl Serialize) -> Result {
    let bytes = serde_json::to_vec(answer).map_err(|why| CallFailed::Failed {
        why: why.to_string(),
    })?;
    Ok(opaque(ANSWER_ARGS, bytes))
}

fn ask(
    question: &Mutex<Question>,
    port: &BlockPort,
    call: &Call,
    dialog: Dialog,
) -> Result<AskRef> {
    let asked = read_ask(call)?;
    let by = if asked.for_program {
        let agent = dialog.agent.ok_or_else(|| {
            Refused::new(
                "no agent that phux knows has this terminal, so nobody would read the answer",
            )
        })?;
        By::Dialog {
            agent,
            waits: dialog.waits,
        }
    } else {
        By::Command
    };
    let payload = AskedPayload {
        id: asked.id.clone(),
        question: asked.question,
        suggestions: asked.suggestions,
        elapsed_seconds: None,
        resource: None,
    };
    let turn = lock(question)
        .open_named(&asked.id, payload, by)
        .map_err(Refused::new)?;
    tell(port, &turn);
    Ok(AskRef {
        id: asked.id,
        revision: Some(turn.revision),
    })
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
    let plain = ProgramNote {
        title: asked.title,
        body: asked.body.unwrap_or_default(),
    };
    let Some((title, body)) = plain.plain() else {
        return Err(Refused::new("the note needs a title").into());
    };
    let body = serde_json::to_vec(&Notify { title, body }).map_err(|why| CallFailed::Failed {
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

    use super::{ANSWER, methods};

    /// As in 1.x, a question and a note are for whoever may bind the pane, and
    /// so is the answer, which may hold a secret.
    #[test]
    fn only_who_may_bind_asks_or_notifies() {
        let need = Need::of(&[Verb::Bind]);
        for spec in methods() {
            assert_eq!(spec.need, need, "{}", spec.name);
            let reads = spec.effect == Effect::Read;
            assert_eq!(reads, spec.name.as_str() == ANSWER, "{}", spec.name);
        }
    }
}
