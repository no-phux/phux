//! What happened, told to every client in the order it did.

use phux_core::Stamp;
use phux_core::block::{
    Block, BlockKey, CreatorName, Delta, Effect, Event, Op, Opaque, RunId, RunState,
};
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::EndWhy;

use super::client::Client;
use super::host::Server;
use super::rest::Heard;
use super::rights::On;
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
                Heard::News(News::Resumed(at)) => self.resumed(at.block, at.run),
                Heard::News(News::Effect(effect)) => self.stop_unheld(&effect),
                Heard::News(News::Up(creator)) => self.up(&creator),
                Heard::News(News::Down { creator, why, .. }) => self.down(&creator, &why),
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
        // Also one that a program took after it had said what it has.
        let put = commit
            .transition
            .deltas
            .iter()
            .filter_map(|delta| match delta {
                Delta::PutBlock(block) if self.can_be_used(block) => Some(block.key),
                _ => None,
            });
        self.are_there(put.collect());
        self.withdraw_after(&before, &commit.transition);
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
                        // `resumed` is told of one that its creator announces or has again.
                        RunState::Running
                            if matches!(commit.op, Op::RunResumed { .. } | Op::Open { .. }) =>
                        {
                            continue;
                        }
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

    /// Tell a creator that has a run again what it may have missed.
    fn resumed(&mut self, block: BlockKey, run: RunId) {
        self.tell_watched(block, run);
        self.size_again(block);
    }

    /// Tell what changed beside the records.
    pub(super) fn announce(&self, news: &edge2::News) {
        self.announce_to(news, |_| true);
    }

    fn announce_to(&self, news: &edge2::News, may: impl Fn(&Client) -> bool) {
        let clients = self.clients.values();
        for client in clients.filter(|client| client.listens() && may(client)) {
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

    /// A creator says something of its own, for those who may hear it.
    ///
    /// That a terminal rang is something every list shows, so it is not told
    /// as an event of its own.
    pub(super) fn reported(&mut self, block: BlockKey, name: &str, body: &Opaque, now: Stamp) {
        let of = self.known.block(block);
        let is_terminal = of.is_some_and(|block| block.made_by.creator == Terminals::name());
        if is_terminal && name == BELL {
            let what = wire::UnseenWhat::Bell;
            let news = self.live.happened(&self.known, block, what, now);
            return self.announce(&news);
        }
        let body = wire::Opaque::new(&body.format, body.bytes.clone());
        let news = self.live.custom(&self.known, block, name, body);
        let flavor = self.registry.flavor_of(block);
        let spec = flavor.and_then(|flavor| flavor.event(name));
        let (Some(spec), Some(of)) = (spec, self.known.block(block)) else {
            return;
        };
        self.announce_to(&news, |client| {
            let may = client.rights.check(&spec.need, On::Block(of), "hear it");
            may.is_ok()
        });
    }

    /// A creator is there, maybe once more, and what it has can be used.
    fn up(&mut self, creator: &CreatorName) {
        self.are_there(self.blocks_of(creator, true));
    }

    fn are_there(&mut self, blocks: Vec<BlockKey>) {
        let news = self.live.down(&self.known, blocks, None);
        self.announce(&news);
    }

    /// The blocks of a creator that can be used now, or those that can't.
    fn blocks_of(&self, creator: &CreatorName, usable: bool) -> Vec<BlockKey> {
        let blocks = self.known.blocks();
        let theirs = blocks.filter(|block| block.made_by.creator == *creator);
        let theirs = theirs.filter(|block| self.can_be_used(block) == usable);
        theirs.map(|block| block.key).collect()
    }

    /// One whose program runs needs whoever holds that. For another, also one
    /// that says itself that its run was lost, its creator is enough.
    fn can_be_used(&self, block: &Block) -> bool {
        let state = block.run.as_ref().map(|run| run.state);
        let runs = state.is_some_and(RunState::may_be_running);
        if runs && state != Some(RunState::Lost) {
            return self.registry.flavor_of(block.key).is_some();
        }
        self.registry.declared_by(&block.made_by.creator).is_some()
    }

    /// When a server starts, no creator is back yet. Each says so itself, and
    /// until then a client need not ask for what nobody can show.
    pub(super) fn starts(&mut self) {
        let all: Vec<_> = self.known.blocks().map(|block| block.key).collect();
        // Nobody listens yet.
        drop(self.live.down(&self.known, all, Some(&away(None))));
    }

    fn down(&mut self, creator: &CreatorName, why: &str) {
        tracing::warn!(%creator, why, "a creator is gone");
        let theirs = self.blocks_of(creator, false);
        let down = away(Some(why));
        let news = self
            .live
            .down(&self.known, theirs.iter().copied(), Some(&down));
        self.announce(&news);
        for block in theirs {
            self.end_views(block, None, EndWhy::CreatorAway);
        }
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

fn away(why: Option<&str>) -> wire::Kept<wire::Down> {
    let down = wire::Down {
        why: wire::DownWhy::CreatorAway.into(),
        note: why.map(str::to_owned),
        again: None,
    };
    down.into()
}
