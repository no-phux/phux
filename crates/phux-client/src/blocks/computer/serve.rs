//! One connection to a computer, from its welcome to its end.

use std::time::Duration;

use phux_client_runtime::connection::phase;
use phux_core::SessionKey;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::server::ToClient;
use tokio::time::{Instant, timeout_at};

use super::hearing::{Hearing, Took};
use super::inner::Inner;
use super::owed::Owed;
use super::{News, Tries, Welcome};
use crate::blocks::line::Line;
use crate::blocks::link::LinkError;

/// What was asked for last may still go out after nobody looks any more.
const LAST_WORDS: Duration = Duration::from_secs(2);

/// More than a person types. How long it takes to go up says nothing about
/// whether the server is there.
const LONG: usize = 4096;

/// What the slowest network that is still waited for takes in a second.
const SLOW: u64 = 8192;

/// Why it is over.
pub(super) enum Ended {
    /// Nobody looks any more.
    Left,
    /// It broke, or the server ended it.
    Lost(LinkError),
}

pub(super) struct Serve<'a> {
    inner: &'a Inner,
    tries: Tries,
    line: Line,
    hearing: Hearing,
    owed: &'a mut Owed,
    shown: Option<SessionKey>,
    /// When something was heard last.
    heard: Instant,
    /// Since when an answer is waited for that says it is still there.
    asked: Option<Instant>,
    /// How much of a long message was here then.
    partial: usize,
    /// How many bytes of long messages were sent.
    long: u64,
    /// How many of them have arrived there.
    arrived: u64,
}

impl<'a> Serve<'a> {
    pub(super) fn new(
        inner: &'a Inner,
        tries: Tries,
        line: Line,
        owed: &'a mut Owed,
    ) -> Result<Self, LinkError> {
        Ok(Self {
            hearing: Hearing::new(&line.hello)?,
            inner,
            tries,
            line,
            owed,
            shown: None,
            heard: Instant::now(),
            asked: None,
            partial: 0,
            long: 0,
            arrived: 0,
        })
    }

    pub(super) async fn run(mut self, welcome: Welcome) -> Ended {
        for (operation, what) in self.inner.once() {
            self.owed.add(operation, what);
        }
        self.inner.settled(self.owed.again(&self.line.hello));
        self.inner.comes(welcome);
        let inner = self.inner;
        let ended = tokio::select! {
            why = self.serve() => Ended::Lost(why),
            () = inner.is_left() => Ended::Left,
        };
        if matches!(ended, Ended::Left) {
            drop(tokio::time::timeout(LAST_WORDS, self.finish()).await);
        }
        ended
    }

    async fn serve(&mut self) -> LinkError {
        if let Err(why) = self.begin() {
            return why;
        }
        loop {
            if let Err(why) = self.step().await {
                return why;
            }
        }
    }

    fn begin(&mut self) -> Result<(), LinkError> {
        let number = || self.inner.number();
        let mut shared = self.inner.lock();
        let asks = self.hearing.begin(&mut shared.records, &number);
        drop(shared);
        self.queue(asks)?;
        self.do_asked()
    }

    /// Do what was asked for before the last one went, and say goodbye.
    async fn finish(&mut self) -> Result<(), LinkError> {
        self.do_asked()?;
        while !self.owed.is_empty() {
            self.step().await?;
        }
        self.line.queue(ask::Detach {})?;
        Ok(self.line.way.flush().await?)
    }

    async fn step(&mut self) -> Result<(), LinkError> {
        let until = self.asked.map_or_else(
            || self.heard + self.tries.quiet,
            |asked| asked + self.answers_within(),
        );
        tokio::select! {
            said = timeout_at(until, self.line.next()) => match said {
                Ok(message) => self.hear(message?),
                Err(_) => self.is_quiet(),
            },
            () = self.inner.is_asked() => self.do_asked(),
        }
    }

    /// The answer comes after everything that goes up before the question.
    fn answers_within(&self) -> Duration {
        self.tries.answers + Duration::from_secs((self.long - self.arrived) / SLOW)
    }

    /// Nothing was heard in time.
    fn is_quiet(&mut self) -> Result<(), LinkError> {
        let partial = self.line.way.partial();
        if self.asked.is_some() && partial == self.partial {
            phase("probe_deadline");
            return Err(LinkError::Silent(self.answers_within()));
        }
        self.partial = partial;
        self.is_it_there()
    }

    fn is_it_there(&mut self) -> Result<(), LinkError> {
        self.asked = Some(Instant::now());
        self.line.queue(ask::Ping { nonce: self.long })
    }

    fn do_asked(&mut self) -> Result<(), LinkError> {
        let asked = self.inner.asked();
        for (operation, what) in asked.once {
            self.owed.add(operation, what);
        }
        self.queue(asked.say)?;
        if asked.moved {
            phase("path_changed");
            self.line.way.moves();
        }
        if asked.look {
            phase("nudge_requested");
        }
        if asked.look || asked.moved {
            self.is_it_there()?;
        }
        if self.shown != asked.shown {
            self.shown = asked.shown;
            self.follow()?;
        }
        self.do_owed()
    }

    fn do_owed(&mut self) -> Result<(), LinkError> {
        let number = || self.inner.number();
        let due = self.owed.due(self.line.hello.server, &number)?;
        self.queue(due)
    }

    fn follow(&mut self) -> Result<(), LinkError> {
        let mut shared = self.inner.lock();
        let number = || self.inner.number();
        let asks = self
            .hearing
            .follow(&mut shared.records, self.shown, &number);
        drop(shared);
        self.queue(asks?)
    }

    fn queue(&mut self, messages: Vec<FromClient>) -> Result<(), LinkError> {
        for message in messages {
            let before = self.line.way.waiting();
            self.line.queue(message)?;
            let len = self.line.way.waiting() - before;
            if len > LONG {
                self.long += len as u64;
                self.line.queue(ask::Ping { nonce: self.long })?;
            }
        }
        Ok(())
    }

    fn hear(&mut self, message: ToClient) -> Result<(), LinkError> {
        self.heard = Instant::now();
        if let ToClient::Pong(pong) = message {
            self.arrived = self.arrived.max(pong.nonce.min(self.long));
            self.asked = None;
            return Ok(());
        }
        // What was on its way before the question is no answer to it, but it
        // may stand in front of one.
        if let Some(asked) = &mut self.asked {
            *asked = self.heard;
        }
        let over = self.owed.hear(&message, self.line.hello.server);
        if !over.is_empty() {
            for (operation, how) in over {
                self.inner.happened(News::Became { operation, how }, |_| {});
            }
            return self.do_owed();
        }
        let mut shared = self.inner.lock();
        let number = || self.inner.number();
        let took = self.hearing.hear(&mut shared.records, message, &number);
        drop(shared);
        match took? {
            Took::Nothing => Ok(()),
            Took::Records(asks) => {
                self.inner.happened(News::Records, |_| {});
                self.queue(asks)?;
                self.follow()
            }
            Took::Not(message) => {
                self.inner.happened(News::Said(message), |_| {});
                Ok(())
            }
        }
    }
}
