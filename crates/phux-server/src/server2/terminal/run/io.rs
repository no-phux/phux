//! What the server asks of a program that runs in a terminal.

use std::sync::atomic::Ordering;
use std::time::Duration;

use phux_agent_session::parent::{AgentParent, AgentParentRequest};
use phux_core::block::Opaque;
use phux_protocol::v2::host::TEXT;
use phux_protocol::v2::terminal::{
    CONVERSATION, END, GET_SCREEN, PORTS, REPORT, USUAL_HISTORY, read_older,
};
use phux_resource::creator::{
    Answer, AnswerVerdict, BlockIo, Call, CallFailed, Carried, Gone, Input, InputAct, InputVerdict,
    Local, OpenView, Refused, Size, Stop, ViewFailed, ViewStart,
};
use phux_terminal_api::actor::ResizeRequest;

use super::super::asks::There;
use super::super::left::draw_or_left;
use super::super::reader::agent_in_front;
use super::super::start::cells;
use super::super::typing::is_click;
use super::super::{VT, asks, carry, lock, named, ports, ready, report, screen, text};
use super::{Prompted, Run};
use crate::server2::before;

impl Run {
    /// What it means for its agent that this was sent.
    fn heed(&self, input: &Input) {
        let agent = self.agent.as_ref();
        match input.act {
            InputAct::Typed | InputAct::Pasted => tell(agent, AgentParentRequest::Answered),
            InputAct::Program => {
                lock(&self.told).prompted = Prompted::Yes;
                tell(agent, AgentParentRequest::MaybeAnswered);
            }
            InputAct::Pointer if is_click(input) => tell(agent, AgentParentRequest::MaybeAnswered),
            InputAct::Pointer | InputAct::Focus => {}
        }
    }
}

impl BlockIo for Run {
    fn input(&self, input: Input) -> Option<InputVerdict> {
        if self.is_over() {
            return Some(InputVerdict::NotTaken);
        }
        let became = self.typed.take(&input);
        // A key may be with the program already, and the rest is on its way.
        let is_sent = became
            .as_ref()
            .is_none_or(|became| matches!(became, InputVerdict::Taken | InputVerdict::Unknown));
        if is_sent {
            self.heed(&input);
        }
        became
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
            let (port, terminal) = (self.port.clone(), self.terminal.clone());
            let told = self.told.clone();
            let there = There {
                waits: false,
                session: self.session.load(Ordering::Relaxed),
                agent: None,
            };
            return Box::pin(async move {
                let mut there = there.seen_for(&call, &terminal).await;
                // What the agent says meanwhile finds this question, or is
                // known to it.
                let told = lock(&told);
                there.waits = told.waits();
                let said = asks::answer(&calls, &question, &port, &call, there);
                drop(told);
                said
            });
        }
        if self.is_over() {
            return ready(Err(Refused::new("its program is gone").into()));
        }
        if call.method.as_str() == REPORT {
            let mut told = lock(&self.told);
            if told.prompted == Prompted::Yes {
                told.prompted = Prompted::Answered;
            }
            drop(told);
            let went_on = asks::went_on(self.question.clone(), self.port.clone());
            let (agent, session) = (self.agent.clone(), self.session.clone());
            return Box::pin(report::answer(agent, session, went_on, call));
        }
        if call.method.as_str() == PORTS {
            return ports::answer(self.proc);
        }
        if call.method.as_str() == CONVERSATION {
            return ready(self.talks(&call));
        }
        if call.method.as_str() == END {
            self.asked.now();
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
        let (terminal, agent) = (self.terminal.clone(), self.agent.clone());
        Box::pin(async move {
            let front = agent_in_front(&terminal).await;
            let became = lock(&question).answer(&answer, &typed, front);
            if became == AnswerVerdict::Taken {
                tell(agent.as_ref(), AgentParentRequest::Answered);
            }
            became
        })
    }

    fn carry(&self) -> Local<Result<Option<Carried>, Refused>> {
        if self.is_over() {
            let left = lock(&self.last).clone();
            return left.map_or_else(|| ready(Ok(None)), |left| left.carry());
        }
        let run = carry::Going {
            key: self.key,
            typed: self.typed.clone(),
            terminal: self.terminal.clone(),
            question: self.question.clone(),
            told: self.told.clone(),
            calls: self.calls.clone(),
            signals: self.signals.clone(),
        };
        Box::pin(carry::carry(run, self.turns.clone()))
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
        self.asked.now();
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
        self.closed.store(true, Ordering::Relaxed);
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
        let (terminal, last) = (self.terminal.clone(), self.last.clone());
        Box::pin(async move {
            let drawn = draw_or_left(&terminal, &last, lines).await;
            let cut = drawn.ok_or_else(|| ViewFailed::Refused {
                why: "it can't be drawn".to_owned(),
            })?;
            Ok(ViewStart::Shared { cut, adapt: None })
        })
    }
}

/// Somebody saw to it, so what a hook said before stands less, or no more.
fn tell(agent: Option<&AgentParent>, what: AgentParentRequest) {
    if let Some(agent) = agent {
        // One that has no room is told by the next key.
        let _ = agent.mailbox.try_send(what);
    }
}
