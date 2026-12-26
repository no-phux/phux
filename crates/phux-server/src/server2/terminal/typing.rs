//! What goes into a terminal, in the order it came.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use phux_core::OperationId;
use phux_protocol::caps::TerminalDefaultColors;
use phux_protocol::input::InputEvent;
use phux_protocol::input::paste::ClipboardData;
use phux_protocol::v2::terminal::{read_colors, read_event, read_events};
use phux_resource::creator::{BlockPort, Input, InputAct, InputVerdict};
use phux_terminal_api::TerminalInput;
use phux_terminal_api::actor::{
    EncodedInputRequest, SetDefaultColorsRequest, TerminalHandle, Turn, WriteCompletion,
    WriteCompletionSink,
};
use phux_terminal_api::input::{InputError, InputPort, LaneEncoder, PreparedInput};
use tokio::sync::{mpsc, oneshot};

use super::reader::Speaker;
use super::{COLORS, EVENT, EVENTS, LastColors, TYPED, lock};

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
    /// Only while the program of this name reads there.
    for_reader: Option<String>,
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
    /// When a person typed last.
    person: Arc<Mutex<Option<Instant>>>,
}

impl Queue {
    pub(super) fn new() -> (Self, Waiting) {
        let (typed, waiting) = mpsc::unbounded_channel();
        let left = Arc::new(AtomicUsize::new(ROOM));
        let person = Arc::default();
        let queue = Self {
            typed,
            left,
            person,
        };
        (queue, Waiting(waiting))
    }

    /// Queue input, if there is room. `None`: what became of it is said
    /// later.
    pub(super) fn take(&self, input: &Input) -> Option<InputVerdict> {
        let what = match read(input) {
            Ok(what) => what,
            Err(why) => return Some(why),
        };
        if !self.is_quiet(input) {
            return Some(InputVerdict::NotTaken);
        }
        let is_queued = self.put(what, input.body.len(), Some(input));
        (!is_queued).then_some(InputVerdict::NotTaken)
    }

    /// Queue the text that a program asked the clipboard for. `false`: there
    /// is no room.
    pub(super) fn answer(&self, text: ClipboardData) -> bool {
        let bytes = text.0.len();
        let selection = b'c';
        let reply = TerminalInput::ClipboardReply { selection, text };
        self.put(What::Event(reply), bytes, None)
    }

    /// `asked` is what a client sent, if this comes from one.
    fn put(&self, what: What, bytes: usize, asked: Option<&Input>) -> bool {
        let Some(room) = Room::take(&self.left, bytes.clamp(LEAST, ROOM)) else {
            return false;
        };
        let typed = Typed {
            what,
            operation: asked.and_then(|input| input.operation),
            turn: Turn::now(),
            for_reader: asked.and_then(|input| input.for_reader.clone()),
            _room: room,
        };
        self.typed.send(typed).is_ok()
    }

    /// Until the terminal has everything that is queued now, or is gone.
    pub(super) async fn all_in(&self) {
        let (seen, is_seen) = oneshot::channel();
        let mark = Typed {
            what: What::Mark(seen),
            operation: None,
            turn: Turn::now(),
            for_reader: None,
            _room: Room {
                left: Arc::clone(&self.left),
                bytes: 0,
            },
        };
        if self.typed.send(mark).is_ok() {
            drop(is_seen.await);
        }
    }

    /// Whether nobody typed for as long as this input asks for. What a person
    /// types is noted.
    fn is_quiet(&self, input: &Input) -> bool {
        let mut person = lock(&self.person);
        if matches!(input.act, InputAct::Typed | InputAct::Pasted) {
            *person = Some(Instant::now());
            return true;
        }
        let quiet = Duration::from_millis(input.quiet_ms.unwrap_or(0).into());
        person.is_none_or(|at| at.elapsed() >= quiet)
    }
}

/// The other end of a [`Queue`].
#[derive(Debug)]
pub(super) struct Waiting(mpsc::UnboundedReceiver<Typed>);

#[derive(Debug)]
enum What {
    Bytes(Vec<u8>),
    Event(TerminalInput),
    Events(Vec<TerminalInput>),
    /// Nothing to type. Whoever waits hears that it was its turn.
    Mark(oneshot::Sender<()>),
    Colors(TerminalDefaultColors),
}

fn refused(why: impl Into<String>) -> InputVerdict {
    InputVerdict::Refused { why: why.into() }
}

fn read(input: &Input) -> Result<What, InputVerdict> {
    if input.format == *TYPED {
        return Ok(What::Bytes(input.body.to_vec()));
    }
    if input.format == *EVENTS {
        let events = read_events(&input.body).ok_or_else(|| refused("those are no events"))?;
        let events = events.into_iter().map(known).collect::<Result<_, _>>()?;
        return Ok(What::Events(events));
    }
    if input.format == *COLORS {
        let colors = read_colors(&input.body);
        return colors
            .map(What::Colors)
            .ok_or_else(|| refused("those are no colors"));
    }
    if input.format != *EVENT {
        return Err(refused(format!(
            "a terminal takes {TYPED}, {EVENT}, {EVENTS} and {COLORS}"
        )));
    }
    let event = read_event(&input.body).ok_or_else(|| refused("that is no event"))?;
    known(event).map(What::Event)
}

fn known(event: InputEvent) -> Result<TerminalInput, InputVerdict> {
    Ok(match event {
        InputEvent::Key(key) => TerminalInput::Key(key),
        InputEvent::Mouse(mouse) => TerminalInput::Mouse(mouse),
        InputEvent::Focus(focus) => TerminalInput::Focus(focus),
        InputEvent::Paste(paste) => TerminalInput::Paste(paste),
        _ => return Err(refused("this build does not know that event")),
    })
}

/// Write what is queued until the terminal is gone. The engine's encoder
/// stays on one thread, so it is in here.
pub(super) async fn write(
    terminal: TerminalHandle,
    last: LastColors,
    port: BlockPort,
    speaker: Speaker,
    mut queue: Waiting,
) {
    let input = &terminal.ordered_input;
    let mut encoder = None;
    while let Some(typed) = queue.0.recv().await {
        let say = |verdict| {
            if let Some(operation) = typed.operation {
                port.input_taken(operation, verdict);
            }
        };
        let credit = input.credits().take().await.since(typed.turn);
        if let Some(name) = typed.for_reader
            && !speaker.is(&terminal, &name).await
        {
            say(InputVerdict::NoReader { name });
            continue;
        }
        let request = match typed.what {
            What::Bytes(bytes) => Ok(Some(EncodedInputRequest::legacy(bytes))),
            What::Colors(colors) => {
                *lock(&last) = Some(colors);
                recolor(&terminal, colors).await;
                Ok(None)
            }
            What::Mark(seen) => {
                let _ = seen.send(());
                Ok(None)
            }
            What::Event(event) => encoder_of(input, &mut encoder)
                .and_then(|encoder| encoder.prepare(&event))
                .map(|event| event.map(PreparedInput::into_request)),
            What::Events(events) => encoder_of(input, &mut encoder)
                .and_then(|encoder| encoder.prepare_batch(&events, ROOM))
                .map(|events| Some(events.into_request())),
        };
        match request {
            // There is nothing to write: the program did not ask for it, such
            // as for the mouse.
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

/// Answer programs with these colors from now on, those too that go on.
async fn recolor(terminal: &TerminalHandle, colors: TerminalDefaultColors) {
    let (reply, done) = oneshot::channel();
    let asked = SetDefaultColorsRequest { colors, reply };
    // When it is gone, nobody asks any more.
    if terminal.set_default_colors.send(asked).await.is_ok() {
        drop(done.await);
    }
}

fn encoder_of<'a>(
    input: &InputPort,
    encoder: &'a mut Option<Box<dyn LaneEncoder>>,
) -> Result<&'a mut Box<dyn LaneEncoder>, InputError> {
    Ok(match encoder {
        Some(encoder) => encoder,
        None => encoder.insert(input.encoder()?),
    })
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
    use phux_resource::creator::{Input, InputAct, InputVerdict};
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
            for_reader: None,
        };
        assert_eq!(queue.take(&input), None);
        let later = Turn::now();
        let typed = waiting.0.try_recv();
        assert!(typed.is_ok_and(|typed| typed.turn < later));
    }

    /// A program can ask to wait for the person, who never waits.
    #[test]
    fn a_program_can_keep_out_of_what_is_being_typed() {
        let (queue, _waiting) = Queue::new();
        let input = |act, quiet_ms| Input {
            operation: None,
            act,
            format: named(TYPED),
            body: "a".into(),
            quiet_ms,
            for_reader: None,
        };
        let hour = Some(3_600_000);
        assert_eq!(queue.take(&input(InputAct::Program, hour)), None);
        assert_eq!(queue.take(&input(InputAct::Typed, None)), None);
        let late = queue.take(&input(InputAct::Program, hour));
        assert_eq!(late, Some(InputVerdict::NotTaken));
        assert_eq!(queue.take(&input(InputAct::Program, None)), None);
        assert_eq!(queue.take(&input(InputAct::Typed, None)), None);
    }
}
