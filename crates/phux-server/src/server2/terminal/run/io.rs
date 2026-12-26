//! What the server asks of a program that runs in a terminal.

use std::time::Duration;

use phux_core::block::Opaque;
use phux_protocol::v2::host::TEXT;
use phux_protocol::v2::terminal::{CONVERSATION, GET_SCREEN, REPORT, USUAL_HISTORY, read_older};
use phux_resource::creator::{
    Answer, AnswerVerdict, BlockIo, Call, CallFailed, Carried, Gone, Input, InputVerdict, Local,
    OpenView, Refused, Size, Stop, ViewFailed, ViewStart,
};
use phux_terminal_api::actor::{ResizeRequest, TerminalResource as _};

use super::super::picture::draw;
use super::super::start::cells;
use super::super::{VT, asks, carry, lock, named, ready, report, screen, text};
use super::{Run, agent_in_front, went_on};
use crate::server2::before;

impl BlockIo for Run {
    fn input(&self, input: Input) -> Option<InputVerdict> {
        if self.is_over() {
            return Some(InputVerdict::NotTaken);
        }
        self.typed.take(&input)
    }

    fn resize(&self, size: Size) -> Result<(), Refused> {
        let (cols, rows) = cells(size)?;
        let asked = ResizeRequest {
            cols,
            rows,
            cell_px: size.cell,
            resync_clients: true,
            resync_only: false,
            resync_for: None,
        };
        let told = self.terminal.resize.try_send(asked);
        told.map_err(|_| Refused::new("its program is gone"))
    }

    fn call(&self, call: Call) -> Local<Result<Opaque, CallFailed>> {
        if call.method.as_str() == GET_SCREEN {
            if let Some(left) = &*lock(&self.last) {
                return left.call(call);
            }
            return Box::pin(screen::answer(self.terminal.clone(), call));
        }
        if call.method.as_str() == TEXT {
            let left = lock(&self.last).clone();
            return left.map_or_else(
                || text::read(self.terminal.clone(), call.clone()),
                |left| left.call(call.clone()),
            );
        }
        if asks::is_one(&call) {
            let (calls, question) = (self.calls.clone(), self.question.clone());
            let done = asks::answer(&calls, &question, &self.port, &call);
            return ready(done);
        }
        if self.is_over() {
            return ready(Err(Refused::new("its program is gone").into()));
        }
        if call.method.as_str() == REPORT {
            let (question, port) = (self.question.clone(), self.port.clone());
            let went_on = move || went_on(&question, &port);
            return Box::pin(report::answer(
                self.agent.clone(),
                self.session.clone(),
                went_on,
                call,
            ));
        }
        if call.method.as_str() == CONVERSATION {
            return ready(self.talks(&call));
        }
        Box::pin(
            self.signals
                .clone()
                .call(self.terminal.clone(), self.typed.clone(), call),
        )
    }

    fn answer(&self, answer: Answer) -> Local<AnswerVerdict> {
        if self.is_over() {
            return ready(AnswerVerdict::TooLate);
        }
        let (question, typed) = (self.question.clone(), self.typed.clone());
        let terminal = self.terminal.clone();
        Box::pin(async move {
            let front = agent_in_front(&terminal).await;
            lock(&question).answer(&answer, &typed, front)
        })
    }

    fn carry(&self) -> Local<Result<Option<Carried>, Refused>> {
        if self.is_over() {
            let left = lock(&self.last).clone();
            return left.map_or_else(|| ready(Ok(None)), |left| left.carry());
        }
        let (typed, terminal) = (self.typed.clone(), self.terminal.clone());
        let (question, told) = (self.question.clone(), self.told.clone());
        let (calls, signals) = (self.calls.clone(), self.signals.clone());
        Box::pin(carry::carry(
            typed, terminal, question, told, calls, signals,
        ))
    }

    fn save(&self) -> Local<Result<Option<Opaque>, Refused>> {
        ready(Ok(None))
    }

    /// The program is told as if its terminal were closed, and what it says
    /// and shows until it is gone is still seen.
    fn stop(&self, how: Stop) {
        if self.is_over() {
            return;
        }
        let Some(proc) = self.proc else {
            self.token.cancel();
            return;
        };
        match how {
            Stop::Now => before::end(&proc, true),
            Stop::Ask { within_ms } => {
                let within = Duration::from_millis(within_ms.into());
                before::end_within(proc, within, self.token.clone());
            }
        }
    }

    fn closed(&self, gone: Gone) {
        self.stop(gone.how);
    }

    fn view(&self, open: OpenView) -> Local<Result<ViewStart, ViewFailed>> {
        let left = lock(&self.last).clone();
        if let Some(left) = left {
            return left.view(open);
        }
        if !open.formats.contains(&named(VT)) {
            return ready(Err(ViewFailed::NoFormat));
        }
        let older = open.up.and_then(|up| read_older(&up));
        let lines = older.unwrap_or(USUAL_HISTORY);
        let terminal = self.terminal.clone();
        Box::pin(async move {
            let drawn = draw(&terminal, lines).await;
            let cut = drawn.ok_or_else(|| ViewFailed::Refused {
                why: "it can't be drawn".to_owned(),
            })?;
            Ok(ViewStart::Shared { cut, adapt: None })
        })
    }
}
