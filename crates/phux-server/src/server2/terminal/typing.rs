//! What goes into a terminal, in the order it came.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use phux_core::OperationId;
use phux_protocol::input::InputEvent;
use phux_protocol::v2::terminal::read_event;
use phux_resource::creator::{BlockPort, Input, InputVerdict};
use phux_terminal_api::TerminalInput;
use phux_terminal_api::actor::{EncodedInputRequest, Turn, WriteCompletion, WriteCompletionSink};
use phux_terminal_api::input::{InputError, InputPort, LaneEncoder};
use tokio::sync::mpsc;

use super::{EVENT, TYPED};

/// Most bytes that wait for a program to read them.
const ROOM: usize = 4 * 1024 * 1024;

/// The least that one input counts for.
const LEAST: usize = 64;

/// One input that there is room for.
#[derive(Debug)]
struct Typed {
    what: What,
    operation: Option<OperationId>,
    /// When it came in. A size that was asked for later does not go first
    /// once the terminal has both.
    turn: Turn,
    _room: Room,
}

/// What one input takes up until it is written.
#[derive(Debug)]
struct Room {
    left: Arc<AtomicUsize>,
    bytes: usize,
}

impl Room {
    fn take(left: &Arc<AtomicUsize>, bytes: usize) -> Option<Self> {
        let less = |left: usize| left.checked_sub(bytes);
        let had = left.try_update(Ordering::Relaxed, Ordering::Relaxed, less);
        had.ok().map(|_| Self {
            left: Arc::clone(left),
            bytes,
        })
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.left.fetch_add(self.bytes, Ordering::Relaxed);
    }
}

/// Input that waits to be written, in the order it came. The terminal itself
/// has room for few at a time, fewer than a person's keys in one burst.
#[derive(Debug, Clone)]
pub(super) struct Queue {
    typed: mpsc::UnboundedSender<Typed>,
    left: Arc<AtomicUsize>,
}

impl Queue {
    pub(super) fn new() -> (Self, Waiting) {
        let (typed, waiting) = mpsc::unbounded_channel();
        let left = Arc::new(AtomicUsize::new(ROOM));
        (Self { typed, left }, Waiting(waiting))
    }

    /// Queue input, if there is room. `None`: what became of it is said
    /// later.
    pub(super) fn take(&self, input: &Input) -> Option<InputVerdict> {
        let what = match read(input) {
            Ok(what) => what,
            Err(why) => return Some(why),
        };
        let bytes = input.body.len().clamp(LEAST, ROOM);
        let Some(room) = Room::take(&self.left, bytes) else {
            return Some(InputVerdict::NotTaken);
        };
        let typed = Typed {
            what,
            operation: input.operation,
            turn: Turn::now(),
            _room: room,
        };
        let is_gone = self.typed.send(typed).is_err();
        is_gone.then_some(InputVerdict::NotTaken)
    }
}

/// The other end of a [`Queue`].
#[derive(Debug)]
pub(super) struct Waiting(mpsc::UnboundedReceiver<Typed>);

#[derive(Debug)]
enum What {
    Bytes(Vec<u8>),
    Event(TerminalInput),
}

fn refused(why: impl Into<String>) -> InputVerdict {
    InputVerdict::Refused { why: why.into() }
}

fn read(input: &Input) -> Result<What, InputVerdict> {
    if input.format == *TYPED {
        return Ok(What::Bytes(input.body.to_vec()));
    }
    if input.format != *EVENT {
        return Err(refused(format!("a terminal takes {TYPED} and {EVENT}")));
    }
    let event = read_event(&input.body).ok_or_else(|| refused("that is no event"))?;
    Ok(What::Event(match event {
        InputEvent::Key(key) => TerminalInput::Key(key),
        InputEvent::Mouse(mouse) => TerminalInput::Mouse(mouse),
        InputEvent::Focus(focus) => TerminalInput::Focus(focus),
        InputEvent::Paste(paste) => TerminalInput::Paste(paste),
        _ => return Err(refused("this build does not know that event")),
    }))
}

/// Write what is queued until the terminal is gone. The engine's encoder
/// stays on one thread, so it is in here.
pub(super) async fn write(input: InputPort, port: BlockPort, mut queue: Waiting) {
    let mut encoder = None;
    while let Some(typed) = queue.0.recv().await {
        let credit = input.credits().take().await.since(typed.turn);
        let request = match typed.what {
            What::Bytes(bytes) => Ok(Some(EncodedInputRequest::legacy(bytes))),
            What::Event(event) => encode(&input, &mut encoder, &event),
        };
        let say = |verdict| {
            if let Some(operation) = typed.operation {
                port.input_taken(operation, verdict);
            }
        };
        match request {
            // The program did not ask for it, such as for the mouse.
            Ok(None) => say(InputVerdict::Taken),
            Err(why) => say(refused(why.to_string())),
            Ok(Some(mut request)) => {
                let (port, operation) = (port.clone(), typed.operation);
                request.completion = Some(WriteCompletionSink::new(move |became| {
                    if let Some(operation) = operation {
                        port.input_taken(operation, verdict(became));
                    }
                }));
                // One that is not taken says so itself, or that nobody can
                // tell.
                drop(input.submit(request.with_credit(credit)));
            }
        }
    }
}

fn encode(
    input: &InputPort,
    encoder: &mut Option<Box<dyn LaneEncoder>>,
    event: &TerminalInput,
) -> Result<Option<EncodedInputRequest>, InputError> {
    let encoder = match encoder {
        Some(encoder) => encoder,
        None => encoder.insert(input.encoder()?),
    };
    let prepared = encoder.prepare(event)?;
    Ok(prepared.map(phux_terminal_api::input::PreparedInput::into_request))
}

fn verdict(became: WriteCompletion) -> InputVerdict {
    match became {
        WriteCompletion::Delivered => InputVerdict::Taken,
        WriteCompletion::Failed => InputVerdict::Unknown,
        WriteCompletion::NotWritten => InputVerdict::NotTaken,
        WriteCompletion::CanonicalLimitExceeded { limit } => {
            refused(format!("the program reads lines of at most {limit} bytes"))
        }
    }
}

#[cfg(test)]
mod tests {
    use phux_resource::creator::{Input, InputAct};
    use phux_terminal_api::actor::Turn;

    use super::super::{TYPED, named};
    use super::Queue;

    #[test]
    fn input_has_its_turn_from_when_it_came() {
        let (queue, mut waiting) = Queue::new();
        let input = Input {
            operation: None,
            act: InputAct::Typed,
            format: named(TYPED),
            body: "a".into(),
            quiet_ms: None,
        };
        assert_eq!(queue.take(&input), None);
        let later = Turn::now();
        let typed = waiting.0.try_recv();
        assert!(typed.is_ok_and(|typed| typed.turn < later));
    }
}
