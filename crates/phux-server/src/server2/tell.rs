//! What happened, told to every client in the order it did.

use std::collections::BTreeSet;

use phux_core::Stamp;
use phux_core::block::{BlockKey, CreatorName, Effect, Event, Opaque, RunState};
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::EndWhy;

use super::host::Server;
use super::rest::Heard;
use super::terminal::{BELL, Terminals};
use super::{before, same};
use crate::creators::{Committed, News};
use crate::edge2::{self, Commit};

impl Server {
    /// Tell everything the registry said since the last time. What that leads
    /// to is told too.
    pub(super) fn tell(&mut self, now: Stamp) {
        while let Some(heard) = self.registry.around_mut().next() {
            match heard {
                Heard::Output { at, output, item } => self.put_out(at, &output, &item),
                Heard::Newest { at, output } => self.renewed(at, &output),
                Heard::News(News::Committed(commit)) => self.committed(&commit),
                Heard::News(News::Live(block)) => self.stirred(block, now),
                Heard::News(News::Effect(effect)) => self.stop_unheld(&effect),
                Heard::News(News::Down { creator, why, .. }) => self.down(&creator, &why),
                Heard::News(News::Up(creator)) => {
                    self.set_down(&creator, None);
                }
                Heard::News(News::Forget(block)) => {
                    self.registry.around_mut().forget(block, None);
                }
                Heard::News(News::Event { at, name, body }) => {
                    self.reported(at.block, name.as_str(), &body, now);
                }
            }
        }
    }

    fn committed(&mut self, commit: &Committed) {
        let before = self.known.clone();
        self.known.commit(&commit.transition);
        let told = Commit {
            before: &before,
            after: &self.known,
            op: &commit.op,
            operation: commit.operation,
            transition: &commit.transition,
            at: commit.at,
        };
        let followed = self.live.follow(&told);
        for client in self.clients.values().filter(|client| client.listens()) {
            match told.events(&self.live, &followed, &client.viewer()) {
                Ok(events) => client.tell(events),
                Err(why) => tracing::error!(%why, "a commit can't be told"),
            }
        }
        if let Some(receipt) = &commit.transition.receipt {
            self.young.note(receipt, commit.at);
        }
        for event in &commit.transition.events {
            match event {
                Event::Left(block, _) => {
                    self.registry.around_mut().forget(*block, None);
                    self.sizes.forget(*block);
                    self.leases.forget(*block);
                    self.end_views(*block, None, EndWhy::BlockGone);
                }
                Event::RunChanged {
                    block, run, state, ..
                } => {
                    let why = match state {
                        RunState::Ended | RunState::Failed => EndWhy::RunEnded,
                        RunState::Lost => EndWhy::CreatorAway,
                        RunState::Running => {
                            self.tell_watched(*block, *run);
                            continue;
                        }
                        RunState::Starting | RunState::Stopping => continue,
                    };
                    self.registry.around_mut().forget(*block, Some(*run));
                    self.end_views(*block, Some(*run), why);
                }
                _ => {}
            }
        }
    }

    /// Tell what changed beside the records.
    pub(super) fn announce(&self, news: &edge2::News) {
        for client in self.clients.values().filter(|client| client.listens()) {
            match news.events(&self.known, &self.live, &client.viewer(), None) {
                Ok(events) => client.tell(events),
                Err(why) => tracing::error!(%why, "a change can't be told"),
            }
        }
    }

    fn stirred(&mut self, block: BlockKey, now: Stamp) {
        let status = self.registry.status(block);
        let status = same::status(&status).into();
        let news = self.live.status(&self.known, block, status, now);
        self.announce(&news);
        let asks = self.registry.asks(block);
        let asks = asks.iter().filter_map(same::record).collect();
        let news = self.live.asks(&self.known, block, asks);
        self.announce(&news);
    }

    /// A creator says something of its own. Whoever listens to the session is
    /// the owner and may observe it; a listener who may not has to be left out
    /// here once there are any.
    ///
    /// That a terminal rang is something every list shows, so it is not told
    /// as an event of its own.
    pub(super) fn reported(&mut self, block: BlockKey, name: &str, body: &Opaque, now: Stamp) {
        let of = self.known.block(block);
        let is_terminal = of.is_some_and(|block| block.made_by.creator == Terminals::name());
        let news = if is_terminal && name == BELL {
            let what = wire::UnseenWhat::Bell;
            self.live.happened(&self.known, block, what, now)
        } else {
            let body = wire::Opaque::new(&body.format, body.bytes.clone());
            self.live.custom(&self.known, block, name, body)
        };
        self.announce(&news);
    }

    fn down(&mut self, creator: &CreatorName, why: &str) {
        tracing::warn!(%creator, why, "a connection of a creator is gone");
        // Another connection of it may be there already.
        if self.registry.is_ready(creator) {
            return;
        }
        for block in self.set_down(creator, Some(why)) {
            self.end_views(block, None, EndWhy::CreatorAway);
        }
    }

    /// Say of every block that its creator is not there, when it is not. It is
    /// said once, when the server starts.
    pub(super) fn say_who_is_away(&mut self) {
        let creators = self.known.blocks().map(|block| &block.made_by.creator);
        let creators: BTreeSet<_> = creators.cloned().collect();
        for creator in creators {
            if !self.registry.is_ready(&creator) {
                self.set_down(&creator, Some("it has not connected yet"));
            }
        }
    }

    /// Why the blocks of `creator` can't be used now, or that they can.
    fn set_down(&mut self, creator: &CreatorName, why: Option<&str>) -> Vec<BlockKey> {
        let blocks = self.known.blocks();
        let theirs = blocks.filter(|block| block.made_by.creator == *creator);
        let theirs: Vec<_> = theirs.map(|block| block.key).collect();
        let down = why.map(|why| {
            let down = wire::Down {
                why: wire::DownWhy::CreatorAway.into(),
                note: Some(why.to_owned()),
                again: None,
            };
            down.into()
        });
        let news = self
            .live
            .down(&self.known, theirs.iter().copied(), down.as_ref());
        self.announce(&news);
        theirs
    }
}

impl Server {
    /// Stop a process that no creator holds, such as one that was still
    /// running when a server came back and whose block is closed now.
    fn stop_unheld(&self, effect: &Effect) {
        if let Effect::Stop {
            block,
            run,
            proc: Some(proc),
            force,
            ..
        } = effect
            && let Some(host) = self.host()
        {
            tokio::task::spawn_local(before::stop(host, block.block, *run, *proc, *force));
        }
    }
}
