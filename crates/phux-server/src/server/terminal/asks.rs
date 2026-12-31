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
use phux_core::process::AgentInFront;
use phux_protocol::kinds::Verb;
use phux_protocol::v2::terminal::{
    ANSWER, ANSWER_ARGS, ASK, ASK_ARGS, AskRef, Asked, CONVERSATION, CONVERSATION_ARGS,
    Conversation, NOTIFY, NOTIFY_BODY, Notify, SENT, UNASK,
};
use phux_resource::creator::{
    BlockPort, Call, CallFailed, Effect, MethodSpec, Need, Refused, Repeat, WebLink,
};
use phux_terminal_api::actor::TerminalHandle;
use phux_terminal_api::agent_detect::ProgramNote;
use serde::Serialize;

use super::question::{By, Kind, Question, Turn};
use super::reader::agent_in_front;
use super::{lock, named, no_such_method};

/// Most calls of one terminal that are remembered.
const MOST: usize = 256;
/// Longest name of a conversation, in bytes.
const MOST_NAME: usize = 256;

const UNKNOWN: &str = "no such question is known here";
/// Of a question that an earlier run had. An answer to it is not stored.
const LOST: &str = "what ran there has ended since, and the question with it; \
                    an answer that nobody read is not kept, so ask again";

type Result<T = Opaque> = std::result::Result<T, CallFailed>;

/// Who may show a dialog of its own in the terminal, of which a hook tells.
#[derive(Debug, Clone, Copy)]
pub(super) struct There {
    /// The agent that has the terminal, if phux knows it.
    pub(super) agent: Option<AgentInFront>,
    /// An agent has a session open there, whichever it is.
    pub(super) session: bool,
    /// It is known to wait already.
    pub(super) waits: bool,
}

impl There {
    /// With the agent, if the call is about a dialog of it.
    pub(super) async fn seen_for(self, call: &Call, terminal: &TerminalHandle) -> Self {
        if call.method.as_str() != ASK || !read_ask(call).is_ok_and(|asked| asked.for_program) {
            return self;
        }
        let agent = agent_in_front(terminal).await;
        Self { agent, ..self }
    }
}

/// Take back what a hook told of for an agent that says it went on.
pub(super) fn went_on(question: Arc<Mutex<Question>>, port: BlockPort) -> impl FnOnce() {
    move || {
        let over = lock(&question).went_on();
        if let Some(over) = over {
            port.withdraw_ask(&over);
        }
    }
}

/// Take back what is open once whoever waits for its answer is gone, however
/// it ended. One at a time looks after a terminal.
pub(super) fn watch(question: &Arc<Mutex<Question>>, port: &BlockPort) {
    let mut now = lock(question);
    if now.is_watched || now.lapses().is_none() {
        return;
    }
    now.is_watched = true;
    drop(now);
    let (question, port) = (question.clone(), port.clone());
    tokio::task::spawn_local(async move {
        loop {
            let until = {
                let mut now = lock(&question);
                let until = now.lapses();
                now.is_watched = until.is_some();
                until
            };
            let Some(until) = until else { return };
            tokio::time::sleep_until(until).await;
            let over = lock(&question).lapse();
            if let Some(id) = over {
                port.withdraw_ask(&id);
            }
        }
    });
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
/// question or post a note for it, as in 1.x, and read the answer. To say again
/// which conversation it has changes nothing.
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
        names: None,
        on_session: false,
        args_schema: None,
        result_schema: None,
        repeat: Repeat::Once,
        timeout_ms: 10_000,
    };
    let conversation = MethodSpec {
        repeat: Repeat::Safe,
        ..method(CONVERSATION)
    };
    let mut methods = Vec::from([ASK, ANSWER, UNASK, NOTIFY].map(method));
    methods.push(conversation);
    methods
}

pub(super) fn is_one(call: &Call) -> bool {
    matches!(call.method.as_str(), ASK | ANSWER | UNASK | NOTIFY)
}

/// Carry out one of the [`methods`]. A repeat of the same operation answers
/// what the first one did.
pub(super) fn answer(
    calls: &Calls,
    question: &Arc<Mutex<Question>>,
    port: &BlockPort,
    call: &Call,
    there: There,
) -> Result {
    if call.method.as_str() == ANSWER {
        // Never remembered as a call is, since it may hold a secret.
        let of = read(call, ANSWER_ARGS)?;
        let (state, is_lost) = {
            let mut question = lock(question);
            question.hears(&of);
            (question.state_of(&of), question.is_lost(&of))
        };
        watch(question, port);
        let state = state.ok_or_else(|| Refused::new(if is_lost { LOST } else { UNKNOWN }))?;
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
        ASK => ask(question, port, call, there).map(Some),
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

fn said(asked: Option<&AskRef>) -> Result {
    asked.map_or_else(|| Ok(sent()), json)
}

fn json(answer: &impl Serialize) -> Result {
    let bytes = serde_json::to_vec(answer).map_err(|why| CallFailed::Failed {
        why: why.to_string(),
    })?;
    Ok(opaque(ANSWER_ARGS, bytes))
}

fn ask(question: &Mutex<Question>, port: &BlockPort, call: &Call, there: There) -> Result<AskRef> {
    let asked = read_ask(call)?;
    let by = if asked.for_program {
        if there.agent.is_none() && !there.session {
            let why = "no agent that phux knows has this terminal, so nobody shows a dialog there";
            return Err(Refused::new(why).into());
        }
        By::Dialog {
            agent: there.agent,
            waits: there.waits,
        }
    } else {
        By::Command
    };
    let link = asked.link.as_deref().map(link_of).transpose()?;
    if link.is_some() && (asked.for_program || !asked.suggestions.is_empty()) {
        let why = "a question about a link is answered with yes or no, and not by an agent";
        return Err(Refused::new(why).into());
    }
    let kind = match link {
        Some(link) => Kind::Link(link),
        None if asked.many => Kind::Many,
        None => Kind::One,
    };
    let payload = AskedPayload {
        id: asked.id.clone(),
        question: asked.question,
        suggestions: asked.suggestions,
        elapsed_seconds: None,
        resource: None,
    };
    let turn = lock(question)
        .open_named(&asked.id, payload, kind, by)
        .map_err(Refused::new)?;
    tell(port, &turn);
    Ok(AskRef {
        id: asked.id,
        revision: Some(turn.revision),
        waits: None,
    })
}

/// What a person may be asked to open, as it reads when it is opened: no host
/// that only looks like another, and no user name in front of it.
fn link_of(raw: &str) -> Result<WebLink> {
    let link = phux_config::open_url::WebLink::parse(raw).map_err(Refused::new)?;
    WebLink::new(link.as_str()).map_err(|_| Refused::new("the link is over 2048 bytes").into())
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

    use super::{ANSWER, methods};

    /// As in 1.x, a question, a note and a conversation are for whoever may bind
    /// the pane, and so is the answer, which may hold a secret.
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
