//! `SEND_DOCUMENT_INPUT`: relay a viewer's typed intent to the document's
//! producer (`docs/resource-kinds.md#producers`). A copy is held until the
//! producer answers so only the asking viewer gets the text; a paste is held
//! briefly so a failed one says so.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use super::engine::DocumentResource as _;
use phux_protocol::wire::frame::{
    AgentEvent, CommandResult, CommandValue, ControlClasses, DocumentInput, ErrorCode, FrameKind,
    OnBehalfOf,
};
use tokio::sync::oneshot;

use super::DocumentApi;
use crate::mailbox::Outbound;
use crate::runtime::commands::CommandContext;
use crate::state::ClientId;

/// How long a copy waits for the producer to read the host clipboard.
const COPY_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a paste waits for the producer's outcome. A producer that
/// predates the answer never sends one, so silence is success.
const PASTE_TIMEOUT: Duration = Duration::from_secs(3);

/// A copy or paste waiting on a producer: its document, the producer that
/// must answer, and where the answer goes. A paste's answer carries reply
/// 0, since a paste names no reply on the wire; the oldest paste waiting
/// on that document and producer takes it.
struct Waiting {
    document: phux_core::ids::ResourceId,
    producer: ClientId,
    paste: bool,
    answer: oneshot::Sender<Result<String, String>>,
}

// ponytail: one process-wide table keyed by a process-wide counter, so two
// servers in one test process never share a token; move it into
// `ServerState` if it ever needs more than insert-and-take.
static NEXT_REPLY: AtomicU32 = AtomicU32::new(1);
static WAITING: LazyLock<Mutex<HashMap<u32, Waiting>>> = LazyLock::new(Mutex::default);

fn waiting() -> std::sync::MutexGuard<'static, HashMap<u32, Waiting>> {
    WAITING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Removes a copy's table entry however its wait ends.
struct Unwait(u32);

impl Drop for Unwait {
    fn drop(&mut self) {
        waiting().remove(&self.0);
    }
}

/// Queue `intent` on the producer's connection as an unjournaled
/// `document_input` event. The producer is the connection that spawned the
/// document; once it is gone the intent is refused, never held. `control`,
/// stamped by a relaying hub, refuses a document of any other class.
/// An `input_activity` naming the sender goes first, so the producer can
/// show who is in control: through a hub, the device it relays for.
pub(super) async fn relay<A: DocumentApi>(
    ctx: &CommandContext,
    terminal_id: &phux_protocol::ids::ResourceId,
    intent: DocumentInput,
    control: Option<ControlClasses>,
    relayed: Option<&OnBehalfOf>,
) -> CommandResult {
    let found = ctx.state.with(|s| {
        let core = s.idspace.resource_from_wire(terminal_id)?;
        let handle = s.resources().handle(core)?.clone();
        let producer = s.resource_producer(core);
        let spawner = s.resources().spawner(core);
        let origin = super::audit::origin(s, ctx.client_id, relayed);
        let held = s.document_input_blocked(core, ctx.client_id);
        Some((
            core,
            handle,
            producer,
            spawner,
            (s.resource_control(core), held),
            origin,
        ))
    });
    let Some((core, handle, producer, spawner, (class, held), origin)) = found else {
        return CommandResult::error(
            ErrorCode::TerminalNotFound,
            format!("no such resource: {terminal_id}"),
        );
    };
    if let Err(error) = handle.document::<A>() {
        return crate::runtime::commands::wrong_resource_kind(error);
    }
    if let DocumentInput::ClipboardText { reply, text } = intent {
        return answer(core, ctx.client_id, reply, text);
    }
    if let Some(allowed) = control
        && !class.is_some_and(|class| allowed.contains(class))
    {
        return CommandResult::error(
            ErrorCode::PermissionDenied,
            format!("input to this {} was not authorized", A::LABEL),
        );
    }
    if held {
        return driven_by_someone_else(A::LABEL);
    }
    let not_connected = || {
        CommandResult::error(
            ErrorCode::NotProducer,
            format!("the {}'s producer is not connected", A::LABEL),
        )
    };
    let (Some(producer), Some(spawner)) = (producer, spawner) else {
        return not_connected();
    };
    let paste = matches!(intent, DocumentInput::Paste { .. });
    let copy = matches!(
        intent,
        DocumentInput::CopyClipboard { .. } | DocumentInput::CopySelection { .. }
    );
    let (intent, held) = if paste || copy {
        let reply = NEXT_REPLY.fetch_add(1, Ordering::Relaxed);
        let (answer, rx) = oneshot::channel();
        waiting().insert(
            reply,
            Waiting {
                document: core,
                producer: spawner,
                paste,
                answer,
            },
        );
        let intent = match intent {
            DocumentInput::CopySelection { cut, .. } => DocumentInput::CopySelection { reply, cut },
            DocumentInput::CopyClipboard { .. } => DocumentInput::CopyClipboard { reply },
            paste => paste,
        };
        (intent, Some((Unwait(reply), rx)))
    } else {
        (intent, None)
    };
    // Best effort: a full mailbox refuses the intent below anyway.
    let _ = producer.try_send(Outbound::Frame(FrameKind::Event {
        terminal: Some(terminal_id.clone()),
        event: AgentEvent::InputActivity { origin },
        stamp: None,
    }));
    let event = FrameKind::Event {
        terminal: Some(terminal_id.clone()),
        event: AgentEvent::DocumentInput { intent },
        stamp: None,
    };
    match producer.try_send(Outbound::Frame(event)) {
        Ok(()) => {}
        Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
            return CommandResult::error(
                ErrorCode::Overflow,
                format!("the {}'s producer is not keeping up", A::LABEL),
            );
        }
        Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => return not_connected(),
    }
    let Some((_unwait, rx)) = held else {
        return CommandResult::Ok;
    };
    settle(paste, A::LABEL, rx).await
}

/// Someone else holds the lease on this app's documents; their hand-back
/// (or the lease's TTL) lets input through again.
fn driven_by_someone_else(label: &str) -> CommandResult {
    CommandResult::error(
        ErrorCode::InputLeaseHeld,
        format!("someone else is driving this {label}"),
    )
}

/// The viewer's result for a held copy or paste, once the producer answers
/// or the wait runs out.
async fn settle(
    paste: bool,
    label: &str,
    rx: oneshot::Receiver<Result<String, String>>,
) -> CommandResult {
    let unavailable = |message: String| CommandResult::Error {
        code: ErrorCode::Unavailable,
        message,
    };
    if paste {
        return match tokio::time::timeout(PASTE_TIMEOUT, rx).await {
            Ok(Ok(Err(message))) => unavailable(message),
            _ => CommandResult::Ok,
        };
    }
    match tokio::time::timeout(COPY_TIMEOUT, rx).await {
        // A producer before phux 0.145 answers an empty clipboard with "".
        Ok(Ok(Ok(text))) if text.is_empty() => unavailable("Nothing copied on the host".to_owned()),
        Ok(Ok(Ok(text))) => CommandResult::OkWith(CommandValue::Bytes(text.into_bytes())),
        Ok(Ok(Err(message))) => unavailable(message),
        Ok(Err(_)) | Err(_) => {
            unavailable(format!("the {label}'s producer did not answer the copy"))
        }
    }
}

/// The producer `client` answers copy `reply` (or, with 0, its oldest
/// paste) on `document`. Anyone else, or a reply nothing waits on, is
/// refused and the copy keeps waiting.
fn answer(
    document: phux_core::ids::ResourceId,
    client: ClientId,
    reply: u32,
    text: Result<String, String>,
) -> CommandResult {
    let mut table = waiting();
    let ours = |w: &Waiting| w.document == document && w.producer == client;
    // Reply 0 answers this producer's oldest paste on the document.
    let reply = if reply == 0 {
        table
            .iter()
            .filter(|(_, w)| w.paste && ours(w))
            .map(|(reply, _)| *reply)
            .min()
            .unwrap_or(0)
    } else {
        reply
    };
    let entry = match table.entry(reply) {
        Entry::Occupied(waiting) if ours(waiting.get()) => Some(waiting.remove()),
        _ => None,
    };
    drop(table);
    let Some(entry) = entry else {
        return CommandResult::error(
            ErrorCode::NotProducer,
            "no copy or paste from this producer is waiting on that reply",
        );
    };
    // The viewer may have given up; its answer then goes nowhere.
    let _ = entry.answer.send(text);
    CommandResult::Ok
}
