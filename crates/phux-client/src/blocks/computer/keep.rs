//! Finds a computer, and finds it again whenever it is lost.

use std::cell::Cell;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::Duration;

use phux_client_runtime::connection::{AttemptTrace, phase};
use phux_client_runtime::{Target, Transport};
use phux_protocol::Version;
use phux_protocol::v2::TypedToken;
use phux_protocol::v2::client::Hello;
use tokio::time::{Instant, sleep, sleep_until, timeout};

use super::inner::Inner;
use super::owed::Owed;
use super::serve::{Ended, Serve};
use super::{State, Tries, Welcome};
use crate::blocks::line::Line;
use crate::blocks::link::LinkError;

/// How long a 2.0 server beside a 1.x one is waited for before the 1.x one is
/// shown. It is looked for further meanwhile.
const BESIDE: Duration = Duration::from_millis(1500);

/// A connection that was up for less has not earned a try at once, and a try
/// that is younger is not given up.
const WAS_UP: Duration = Duration::from_secs(1);

/// How often it is seen whether something ran out.
const SEES: Duration = Duration::from_secs(1);

pub(super) struct Keep {
    pub(super) inner: Arc<Inner>,
    pub(super) target: Target,
    pub(super) name: String,
    pub(super) tries: Tries,
    /// The connection before, whose place the next one takes.
    pub(super) before: Cell<Option<TypedToken>>,
}

enum Found {
    /// This one, and whether a 1.x server is there too.
    New(Box<Line>, bool),
    /// None of 2.0.
    Not(LinkError),
}

impl Keep {
    /// Until nobody has the [`Computer`](super::Computer) any more.
    pub(super) async fn run(self) {
        let mut owed = Owed::default();
        let mut wait = Duration::ZERO;
        let connection = AttemptTrace::connection();
        for attempt in 1.. {
            let record = AttemptTrace::new(connection, attempt);
            record.record("attempt_started");
            let is_over = record.scope(self.once(&mut owed, &mut wait)).await;
            if is_over.is_break() {
                record.record("session_ended");
                return;
            }
        }
    }

    /// One try, and all that comes of it until it is time for the next.
    async fn once(&self, owed: &mut Owed, wait: &mut Duration) -> ControlFlow<()> {
        let found = tokio::select! {
            found = self.meanwhile(owed, None, self.find_now()) => found,
            () = self.inner.is_left() => return left(),
        };
        let why = match found {
            Found::New(line, old_too) => {
                let since = Instant::now();
                match self.serve(*line, old_too, owed).await {
                    Ended::Left => return left(),
                    Ended::Lost(why) => {
                        if since.elapsed() >= WAS_UP {
                            *wait = Duration::ZERO;
                        }
                        why
                    }
                }
            }
            Found::Not(why) => why,
        };
        phase(end(&why));
        let state = of(&why, &self.target);
        let shut = match &state {
            State::Old => Some("that computer runs phux 1.x"),
            State::Refused(_) => Some("that computer does not let this one in"),
            _ => None,
        };
        self.inner.is(state);
        let next = async {
            tokio::select! {
                () = sleep(*wait), if shut.is_none() => false,
                () = self.inner.is_looked_for() => true,
            }
        };
        let is_wanted = tokio::select! {
            is_wanted = self.meanwhile(owed, shut, next) => is_wanted,
            () = self.inner.is_left() => return ControlFlow::Break(()),
        };
        if is_wanted {
            *wait = Duration::ZERO;
        }
        *wait = self.tries.ladder.next(*wait);
        ControlFlow::Continue(())
    }

    /// Wait for something while no connection is there, and tell what becomes of
    /// all that is owed: nobody else does, if none ever comes. `shut`: why none
    /// is to come.
    async fn meanwhile<T>(
        &self,
        owed: &mut Owed,
        shut: Option<&str>,
        something: impl Future<Output = T>,
    ) -> T {
        let mut something = std::pin::pin!(something);
        loop {
            for (operation, what) in self.inner.once() {
                owed.add(operation, what);
            }
            let over = match shut {
                Some(why) => owed.ends(why),
                None => owed.runs_out(),
            };
            self.inner.settled(over);
            tokio::select! {
                came = &mut something => return came,
                () = self.inner.is_asked() => {}
                // Not until it runs out: that clock stands still in a phone
                // that sleeps.
                () = sleep(SEES), if !owed.is_empty() => {}
            }
        }
    }

    /// Find it. Somebody who wants it looked for now is not told to wait for a
    /// try that began on another network.
    async fn find_now(&self) -> Found {
        loop {
            let since = Instant::now();
            let again = async {
                self.inner.is_looked_for().await;
                sleep_until(since + WAS_UP).await;
            };
            tokio::select! {
                found = self.find() => return found,
                () = again => phase("nudge_requested"),
            }
        }
    }

    /// One that is silent is not over, and may bring later what was typed again
    /// by then. So the server is told which one it was.
    fn hello(&self) -> Hello {
        Hello {
            typed_resume: self.before.get(),
            ..Hello::new(&self.name)
        }
    }

    async fn find(&self) -> Found {
        match Line::dial(&self.target, self.hello(), self.tries.within).await {
            Ok(line) => Found::New(Box::new(line), false),
            Err(LinkError::Old) => self.find_beside().await,
            Err(why) => Found::Not(why),
        }
    }

    /// A 1.x server is there, and has the port.
    async fn find_beside(&self) -> Found {
        let Some(target) = self.target.beside_old() else {
            return Found::Not(LinkError::Old);
        };
        phase("beside_old");
        let mut dial = std::pin::pin!(Line::dial(&target, self.hello(), self.tries.within));
        let line = if let Ok(line) = timeout(BESIDE, &mut dial).await {
            line
        } else {
            self.inner.is(State::Old);
            dial.await
        };
        match line {
            Ok(line) => Found::New(Box::new(line), true),
            Err(why) => {
                phase(end(&why));
                Found::Not(LinkError::Old)
            }
        }
    }

    async fn serve(&self, line: Line, old_too: bool, owed: &mut Owed) -> Ended {
        let hello = &line.hello;
        self.before.set(hello.typed_stream);
        let welcome = Welcome {
            host: hello.host,
            client: hello.client,
            you: hello.you.as_ref().map(|you| Arc::new(you.known.clone())),
            protocol: Version {
                major: hello.major,
                minor: hello.minor,
                patch: hello.patch,
            },
            version: hello
                .program
                .rsplit(' ')
                .next()
                .unwrap_or_default()
                .to_owned(),
            typed: hello.typed_resumed,
            old_too,
        };
        match Serve::new(&self.inner, self.tries, line, owed) {
            Ok(serve) => serve.run(welcome).await,
            Err(why) => Ended::Lost(why),
        }
    }
}

/// Nobody looks any more.
fn left() -> ControlFlow<()> {
    phase("end_closed");
    ControlFlow::Break(())
}

/// Why it stopped, for the record.
const fn end(why: &LinkError) -> &'static str {
    match why {
        LinkError::Old => "end_old",
        LinkError::NotLetIn(_)
        | LinkError::Refused(_)
        | LinkError::Newer
        | LinkError::Dismissed => "end_refused",
        LinkError::Nonsense(_) => "end_nonsense",
        LinkError::Unreached(_)
        | LinkError::Io(_)
        | LinkError::Over(_)
        | LinkError::Silent(_)
        | LinkError::NotOne(_) => "end_dropped",
    }
}

/// How it is after that.
fn of(why: &LinkError, target: &Target) -> State {
    match why {
        // The view of 1.x goes no such way.
        LinkError::Old if matches!(target.transport, Transport::Linked { .. }) => {
            State::Refused(why.to_string())
        }
        LinkError::Old => State::Old,
        LinkError::NotLetIn(_)
        | LinkError::Refused(_)
        | LinkError::Newer
        | LinkError::Dismissed => State::Refused(why.to_string()),
        why => State::Looking {
            why: Some(why.to_string()),
        },
    }
}

#[cfg(test)]
mod tests;
