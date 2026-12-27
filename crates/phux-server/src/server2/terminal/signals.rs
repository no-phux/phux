//! What is sent to the program of a terminal once: signals, by the methods
//! [`SIGNAL`] and [`END`], and the clipboard.

use std::collections::VecDeque;
use std::sync::Arc;

use phux_core::OperationId;
use phux_core::Stamp;
use phux_core::block::Opaque;
use phux_protocol::ClientId;
use phux_protocol::input::paste::ClipboardData;
use phux_protocol::kinds::Verb;
use phux_protocol::v2::terminal::{CLIPBOARD, END, SENT, SIGNAL, SIGNAL_ARGS, Signal, SignalArgs};
use phux_protocol::wire::frame::TerminalSignal;
use phux_resource::creator::{
    Call, CallFailed, Effect, MethodSpec, Need, REMEMBER_MS, Refused, Repeat,
};
use phux_terminal_api::actor::{ControlRequest, TerminalHandle};
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, oneshot};

use super::typing::Queue;
use super::{clipboard, named, no_such_method};
use crate::state::now_stamp;

/// Most calls of one terminal that are remembered.
const MOST: usize = 4096;

type Result<T = Opaque> = std::result::Result<T, CallFailed>;

/// What became of each call. It is locked for as long as one is carried out,
/// so a repeat waits for the first and gets its result.
#[derive(Debug, Clone, Default)]
pub(super) struct Signals(Arc<Mutex<VecDeque<Sent>>>);

/// What became of one.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Sent {
    at: Stamp,
    operation: OperationId,
    result: Result<()>,
}

#[derive(Debug)]
enum What {
    Signal(TerminalSignal),
    Clipboard(ClipboardData),
}

/// Both methods for signals, as they are declared.
pub(super) fn methods() -> Vec<MethodSpec> {
    let method = |name, effect| MethodSpec {
        name: named(name),
        effect,
        need: Need::of(&[Verb::Signal]),
        drives: false,
        names: None,
        args_schema: None,
        result_schema: None,
        repeat: Repeat::Once,
        timeout_ms: 10_000,
    };
    vec![
        method(SIGNAL, Effect::Write),
        method(END, Effect::Dangerous),
    ]
}

/// What a call asks for. Only [`END`] ends a program, since only that is
/// declared to.
fn read(call: &Call) -> Result<What> {
    if call.method.as_str() == CLIPBOARD {
        return clipboard::read(call).map(What::Clipboard);
    }
    if call.args.format.as_ref() != SIGNAL_ARGS {
        return Err(Refused::new(format!("its arguments are {SIGNAL_ARGS}")).into());
    }
    let args = serde_json::from_slice(&call.args.bytes);
    let args: SignalArgs = args.map_err(|why| Refused::new(why.to_string()))?;
    let signal = match (call.method.as_str(), args.signal) {
        (SIGNAL, Signal::Interrupt) => TerminalSignal::Interrupt,
        (SIGNAL, Signal::Freeze) => TerminalSignal::Freeze,
        (SIGNAL, Signal::Resume) => TerminalSignal::Resume,
        (END, Signal::Terminate) => TerminalSignal::Terminate,
        (END, Signal::Kill) => TerminalSignal::Kill,
        (SIGNAL | END, _) => {
            return Err(Refused::new("that signal is for the other method").into());
        }
        _ => return Err(no_such_method(call)),
    };
    Ok(What::Signal(signal))
}

impl Signals {
    /// Go on with those of the server process before.
    pub(super) fn of(sent: Vec<Sent>) -> Self {
        Self(Arc::new(Mutex::new(sent.into())))
    }

    /// All of them, once none is being carried out.
    pub(super) async fn all(&self) -> Vec<Sent> {
        self.0.lock().await.iter().cloned().collect()
    }

    pub(super) async fn call(self, terminal: TerminalHandle, typed: Queue, call: Call) -> Result {
        let what = read(&call)?;
        let Some(operation) = call.operation else {
            return Err(Refused::new("it does more than read").into());
        };
        let mut sent = self.0.lock().await;
        let now = now_stamp();
        let is_old =
            |sent: &Sent| now.as_millis().saturating_sub(sent.at.as_millis()) > REMEMBER_MS;
        while sent.front().is_some_and(is_old) {
            sent.pop_front();
        }
        if let Some(sent) = sent.iter().find(|sent| sent.operation == operation) {
            return sent.result.clone().map(|()| delivered());
        }
        let result = match what {
            What::Signal(signal) => send(&terminal, signal).await,
            What::Clipboard(text) => {
                if typed.answer(text) {
                    Ok(())
                } else {
                    Err(Refused::new("there is no room for it").into())
                }
            }
        };
        if sent.len() == MOST {
            sent.pop_front();
        }
        sent.push_back(Sent {
            at: now,
            operation,
            result: result.clone(),
        });
        drop(sent);
        result.map(|()| delivered())
    }
}

fn delivered() -> Opaque {
    Opaque {
        format: SENT.into(),
        bytes: Vec::new().into(),
    }
}

async fn send(terminal: &TerminalHandle, signal: TerminalSignal) -> Result<()> {
    let (reply, answer) = oneshot::channel();
    let request = ControlRequest::Signal {
        signal,
        // These are of 1.x, and nobody reads them here.
        input_holder: None,
        by: ClientId::new(0),
        operation_id: None,
        reply,
    };
    let gone = |_| Refused::new("its program is gone");
    terminal.control.send(request).await.map_err(gone)?;
    match answer.await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(why)) => Err(CallFailed::Failed { why }),
        Err(_) => Err(CallFailed::Unknown {
            why: "its program ended meanwhile".to_owned(),
        }),
    }
}
