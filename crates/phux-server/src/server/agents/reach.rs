//! How the agent of a session is reached.

use std::fmt::Debug;
use std::sync::Arc;

use phux_core::block::BlockKey;
use phux_protocol::v2::agent::Fresh;
use phux_resource::creator::Local;
use phux_talk::{Heard, NoService, Service, Talk, Talks};

use super::super::terminal::Terminals;

/// Finds the servers of agents and talks with them. In the tests of this there
/// is no agent.
pub(in crate::server) trait Reach: Debug + Send + Sync + 'static {
    /// Where one is found. Two are equal that are the same program's.
    type Service: Clone + Debug + PartialEq + Send + Sync + 'static;

    /// The one that the program in front of `host` uses now, which `provider`
    /// made.
    fn find(&self, host: BlockKey, provider: &str) -> Local<Result<Self::Service, NoService>>;

    /// Follow one session of it, or the one that is `fresh` and that the first
    /// thing that is told begins.
    fn start(&self, service: Self::Service, session: &str, fresh: Option<Fresh>) -> (Talk, Heard);
}

/// The agents in the terminals of this server.
#[derive(Debug)]
pub(in crate::server) struct Here {
    terminals: Arc<Terminals>,
    talks: Talks,
}

impl Here {
    pub(in crate::server) fn new(terminals: Arc<Terminals>) -> Self {
        Self {
            terminals,
            talks: Talks::new(),
        }
    }
}

impl Reach for Here {
    type Service = Service;

    fn find(&self, host: BlockKey, provider: &str) -> Local<Result<Service, NoService>> {
        let (terminals, provider) = (self.terminals.clone(), provider.to_owned());
        Box::pin(async move {
            let leader = terminals.leader(host).await;
            let leader = leader.ok_or(NoService::NotInFront)?;
            // It reads files.
            let found = tokio::task::spawn_blocking(move || Service::of(&provider, leader));
            found.await.unwrap_or(Err(NoService::NotInFront))
        })
    }

    fn start(&self, service: Service, session: &str, fresh: Option<Fresh>) -> (Talk, Heard) {
        self.talks.start(service, session, fresh)
    }
}
