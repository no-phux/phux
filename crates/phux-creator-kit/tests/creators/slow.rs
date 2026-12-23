//! A creator may be slow, or far away. That is no fault, and the checks must
//! not take it for one.

use std::cell::Cell;
use std::time::Duration;

use phux_core::block::{CreatorName, ExternalId};
use phux_creator_kit::conformance::{Clock, check};
use phux_creator_kit::{
    BoardSubject, EchoSubject, Form, Link, Samples, StandInSubject, Subject, TimerSubject, link,
};
use phux_resource::creator::Local;
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep_until};

/// How long each line is on its way: always so long, or anything from
/// nothing to 200 ms, a different series for each seed.
#[derive(Debug, Clone, Copy)]
enum Way {
    Always(Duration),
    Random(u64),
}

impl Way {
    const fn next(&mut self) -> Duration {
        match self {
            Self::Always(each) => *each,
            Self::Random(seed) => {
                *seed = seed
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                Duration::from_millis((*seed >> 33) % 201)
            }
        }
    }
}

/// Carry lines that take a while. Many may be on their way at once, and none
/// overtakes another.
fn carry(mut from: mpsc::Receiver<String>, to: mpsc::Sender<String>, mut way: Way) {
    let (send, mut on_its_way) = mpsc::unbounded_channel();
    tokio::task::spawn_local(async move {
        while let Some(line) = from.recv().await {
            if send.send((Instant::now() + way.next(), line)).is_err() {
                return;
            }
        }
    });
    tokio::task::spawn_local(async move {
        while let Some((arrives, line)) = on_its_way.recv().await {
            sleep_until(arrives).await;
            if to.send(line).await.is_err() {
                return;
            }
        }
    });
}

struct Far<S> {
    inner: S,
    way: Way,
    connections: Cell<u64>,
}

impl<S: Subject> Subject for Far<S> {
    fn creator(&self) -> CreatorName {
        self.inner.creator()
    }

    fn form(&self) -> Form {
        self.inner.form()
    }

    fn connect(&self) -> Link {
        let n = self.connections.replace(self.connections.get() + 1);
        let way = |at| match self.way {
            Way::Random(seed) => Way::Random(seed * 1000 + 2 * n + at),
            always @ Way::Always(_) => always,
        };
        let creator = self.inner.connect();
        let (ours, theirs) = link();
        carry(creator.recv, ours.send, way(0));
        carry(ours.recv, creator.send, way(1));
        theirs
    }

    fn hand_over(&self) -> Local<()> {
        self.inner.hand_over()
    }

    fn stir(&self) -> bool {
        self.inner.stir()
    }

    fn began(&self) -> Option<usize> {
        self.inner.began()
    }

    fn go_private(&self) -> Option<(ExternalId, String)> {
        self.inner.go_private()
    }

    fn redials(&self) -> Option<bool> {
        self.inner.redials()
    }

    fn samples(&self) -> Samples {
        self.inner.samples()
    }
}

/// Every check says of it what it says of the same creator nearby.
fn is_no_worse<S: Subject>(make: fn() -> S) {
    let near = check(Clock::Paused, make);
    let always = Way::Always(Duration::from_millis(60));
    for way in std::iter::once(always).chain((0..5).map(Way::Random)) {
        let far = check(Clock::Paused, || Far {
            inner: make(),
            way,
            connections: Cell::new(0),
        });
        assert_eq!(far.failures(), Vec::<String>::new(), "{way:?}\n{far}");
        assert_eq!(far.skipped(), near.skipped(), "{way:?}\n{far}");
    }
}

#[test]
fn a_slow_campfire_passes_every_check() {
    is_no_worse(StandInSubject::default);
}

#[test]
fn a_slow_timer_passes_every_check() {
    is_no_worse(TimerSubject::default);
}

#[test]
fn a_slow_terminal_passes_every_check() {
    is_no_worse(EchoSubject::default);
}

#[test]
fn a_slow_board_passes_every_check() {
    is_no_worse(BoardSubject::default);
}
