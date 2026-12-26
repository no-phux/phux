//! Hand the program over to the next server process, and take it back when
//! that never comes.
//!
//! The picture and the terminal have to fit: nothing the program wrote may be
//! in neither. So the reader stops first, what it had read is taken in like
//! any other output, and only then the terminal is drawn. What the program
//! writes later stays in the PTY, for whoever reads that next. Everything
//! typed before is written by then.

use phux_terminal_api::handoff::{
    ProcessHandoff, TakeBack, TakenBack, UpgradeHandleRequest, Wants,
};
use tokio::sync::oneshot;

use super::{EncodedInputRequest, TerminalActor, WriteCompletion, WriteCompletionSink, warn};

/// How far this is.
#[derive(Debug, Default)]
pub(super) enum Leave {
    #[default]
    No,
    /// The reader was told to stop. Its last output is on its way.
    Reading(UpgradeHandleRequest),
    /// What was typed is being written.
    Typing {
        written: oneshot::Receiver<bool>,
        request: UpgradeHandleRequest,
        handoff: Box<ProcessHandoff>,
        back: TakenBack,
    },
    /// Handed over, until the receiver lets go of it.
    Gone(TakenBack),
}

/// What comes next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    /// Everything typed is written.
    Written,
    /// Nobody takes it.
    Back,
}

impl Leave {
    /// Until something is to be done. A call that is dropped loses nothing.
    pub(super) async fn next(&mut self) -> Step {
        match self {
            Self::No | Self::Reading(_) => std::future::pending().await,
            Self::Typing {
                written, request, ..
            } => tokio::select! {
                is_written = written => match is_written {
                    Ok(true) => Step::Written,
                    _ => Step::Back,
                },
                () = request.reply.closed() => Step::Back,
            },
            Self::Gone(back) => {
                back.wait().await;
                Step::Back
            }
        }
    }
}

impl TerminalActor {
    /// Begin to hand the program over.
    pub(super) fn leave(&mut self, request: UpgradeHandleRequest) {
        if matches!(request.wants, Wants::Copy { .. }) {
            let copy = self.handoff(TakeBack::new().0, request.wants);
            let is_new = copy.engine.is_some();
            let is_taken = request.reply.send(copy).is_ok();
            self.copied.set(is_taken && (is_new || self.copied.get()));
            return;
        }
        if self.process.stop_reading() {
            self.leave = Leave::Reading(request);
        } else {
            // There is no reader, or it has stopped for an earlier request.
            self.has_read(request);
        }
    }

    /// The reader is gone and everything it read is in the terminal. `false`:
    /// nobody stopped it.
    pub(super) fn reader_stopped(&mut self) -> bool {
        let Leave::Reading(request) = std::mem::take(&mut self.leave) else {
            return false;
        };
        self.process.pty_rx = None;
        self.has_read(request);
        true
    }

    fn has_read(&mut self, request: UpgradeHandleRequest) {
        self.land_native_capture();
        let (hold, back) = TakeBack::new();
        let handoff = Box::new(self.handoff(hold, request.wants));
        if self.process.pty.is_none() {
            drop(request.reply.send(*handoff));
            return;
        }
        let (say, written) = oneshot::channel();
        let mut last = EncodedInputRequest::legacy_probe(Vec::new(), false);
        last.completion = Some(WriteCompletionSink::new(move |became| {
            let _ = say.send(became == WriteCompletion::Delivered);
        }));
        self.process.submit(last);
        self.leave = Leave::Typing {
            written,
            request,
            handoff,
            back,
        };
    }

    pub(super) fn leave_step(&mut self, step: Step) {
        let leave = std::mem::take(&mut self.leave);
        if let (
            Step::Written,
            Leave::Typing {
                request,
                handoff,
                back,
                ..
            },
        ) = (step, leave)
        {
            // Nobody there lets go of it at once, which gives it back.
            drop(request.reply.send(*handoff));
            self.leave = Leave::Gone(back);
            return;
        }
        if let Err(why) = self.process.read_on() {
            warn!(%why, "a terminal that was to be handed over can't be read again");
        }
    }
}
