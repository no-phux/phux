//! What goes into a terminal, in the order it came.

use phux_core::OperationId;
use phux_protocol::input::InputEvent;
use phux_protocol::v2::terminal::read_event;
use phux_resource::creator::{BlockPort, Input, InputVerdict};
use phux_terminal_api::TerminalInput;
use phux_terminal_api::actor::{
    EncodedInputRequest, InputCredit, WriteCompletion, WriteCompletionSink,
};
use phux_terminal_api::input::{InputError, InputPort, LaneEncoder};
use tokio::sync::mpsc;

use super::{EVENT, TYPED};

/// One input that the terminal has room for.
#[derive(Debug)]
pub(super) struct Typed {
    what: What,
    operation: Option<OperationId>,
    credit: InputCredit,
}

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

/// Queue input, if there is room. `None`: what became of it is said later.
pub(super) fn take(
    port: &InputPort,
    queue: &mpsc::UnboundedSender<Typed>,
    input: &Input,
) -> Option<InputVerdict> {
    let what = match read(input) {
        Ok(what) => what,
        Err(why) => return Some(why),
    };
    // The credits bound the queue too.
    let Some(credit) = port.credits().try_take() else {
        return Some(InputVerdict::NotTaken);
    };
    let typed = Typed {
        what,
        operation: input.operation,
        credit,
    };
    let is_gone = queue.send(typed).is_err();
    is_gone.then_some(InputVerdict::NotTaken)
}

/// Write what is queued until the terminal is gone. The engine's encoder
/// stays on one thread, so it is in here.
pub(super) async fn write(
    input: InputPort,
    port: BlockPort,
    mut queue: mpsc::UnboundedReceiver<Typed>,
) {
    let mut encoder = None;
    while let Some(typed) = queue.recv().await {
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
                drop(input.submit(request.with_credit(typed.credit)));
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
