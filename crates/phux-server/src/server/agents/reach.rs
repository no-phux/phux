//! How the agent of a session is reached.

use std::fmt::Debug;
use std::sync::Arc;

use phux_core::block::BlockKey;
use phux_protocol::v2::agent::{About, Fresh};
use phux_resource::creator::Local;
use phux_talk::{Heard, NoService, Program, Service, Talk, Talks, Way};

use super::super::terminal::Terminals;
use super::readers::Talkers;

/// Finds the servers of agents and talks with them. In the tests of this there
/// is no agent.
pub(in crate::server) trait Reach: Debug + Send + Sync + 'static {
    /// Where one is found. Two are equal that are the same program's.
    type Service: Clone + Debug + PartialEq + Send + Sync + 'static;

    /// The one that the program in front of `host` uses now, whose session is
    /// `about`.
    fn find(&self, host: BlockKey, about: &About) -> Local<Result<Self::Service, NoService>>;

    /// Whether something can be said to an agent there, or it is only read.
    fn takes_words(&self, service: &Self::Service) -> bool;

    /// Follow one session of it, or the one that is `fresh` and that the first
    /// thing that is told begins.
    fn start(&self, service: Self::Service, session: &str, fresh: Option<Fresh>) -> (Talk, Heard);
}

/// The agents in the terminals of this server.
#[derive(Debug)]
pub(in crate::server) struct Here {
    terminals: Arc<Terminals>,
    talkers: Arc<Talkers>,
    talks: Talks,
}

impl Here {
    pub(in crate::server) fn new(terminals: Arc<Terminals>, talkers: Arc<Talkers>) -> Self {
        Self {
            terminals,
            talkers,
            talks: Talks::new(),
        }
    }
}

impl Reach for Here {
    type Service = Way;

    fn find(&self, host: BlockKey, about: &About) -> Local<Result<Way, NoService>> {
        let (terminals, provider) = (self.terminals.clone(), about.provider.clone());
        let reader = self.talkers.reader(&provider);
        let pid = about.pid;
        Box::pin(async move {
            let leader = terminals.leader(host).await;
            let leader = leader.ok_or(NoService::NotInFront)?;
            // It reads files.
            let found = tokio::task::spawn_blocking(move || {
                if let Some(reader) = reader {
                    return Program::of(reader, leader, pid).map(Way::Program);
                }
                Service::of(&provider, leader).map(Way::Service)
            });
            found.await.unwrap_or(Err(NoService::NotInFront))
        })
    }

    fn takes_words(&self, service: &Way) -> bool {
        service.takes_words()
    }

    fn start(&self, service: Way, session: &str, fresh: Option<Fresh>) -> (Talk, Heard) {
        self.talks.start(service, session, fresh)
    }
}
