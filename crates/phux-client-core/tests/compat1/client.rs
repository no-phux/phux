//! One client of a 1.x server, written as a 2.0 one is.

use phux_client_core::blocks::compat1::{Compat1, Send1, Server1, Told1};
use phux_client_core::blocks::{
    Done, Heard, HostView, Mirror, NotDone, Outcome, Own, Port as _, Request, SessionView,
};
use phux_core::block::{BlockKey, TabKey};
use phux_core::{OperationId, ResourceKey, SessionKey, Stamp};
use phux_protocol::caps::{ServerFeatureExt2Set, ServerFeatureExtSet, ServerFeatureSet};
use phux_protocol::ids::ServerInstance;
use phux_protocol::wire::frame::OrgFilter;

use crate::server::{INSTANCE, Server};

pub struct Client {
    pub compat: Compat1,
    pub session: SessionKey,
    pub mirror: Mirror,
    pub host: Mirror<HostView>,
    pub own: Own,
    pub outcomes: Vec<Outcome>,
    operations: u128,
}

pub fn new_server() -> Server1 {
    Server1 {
        instance: ServerInstance::new(*INSTANCE.as_bytes()),
        name: "here".to_owned(),
        client: Some(1),
        features: ServerFeatureSet::all(),
        ext: ServerFeatureExtSet::all(),
        ext2: ServerFeatureExt2Set::all(),
    }
}

/// The block that a 1.x record is.
pub const fn block(key: ResourceKey) -> BlockKey {
    BlockKey::from_bytes(*key.as_bytes())
}

impl Client {
    pub fn new(server: &Server, session: SessionKey, number: u8) -> Self {
        let mut client = Self {
            compat: Compat1::new(),
            session,
            mirror: Mirror::new(),
            host: Mirror::new(),
            own: Own::new(Some(1)),
            outcomes: Vec::new(),
            operations: u128::from(number) << 64,
        };
        client.compat.clock(Stamp(1_000));
        client.compat.connected(new_server());
        client.sync(server);
        client.read();
        client
    }

    pub fn read(&mut self) {
        if let Some(read) = self.compat.read(self.session) {
            assert_eq!(self.mirror.read(read), Heard::Changed);
        }
        if let Some(read) = self.compat.read_host() {
            assert_eq!(self.host.read(read), Heard::Changed);
        }
    }

    /// Read what the server has now, as a client does when an event says so.
    pub fn fetch(&mut self, server: &Server) {
        self.compat
            .records(OrgFilter::All, &server.page(OrgFilter::All));
        for old in server.org.sessions() {
            let key = old.arrangement.unwrap();
            let key = phux_protocol::ids::ArrangementKey::new(*key.as_bytes()).unwrap();
            self.compat.arrangement(server.arrangement(key).unwrap());
        }
        assert!(self.compat.missing().is_empty());
    }

    /// Take in what the adapter tells.
    pub fn hear(&mut self) {
        for told in self.compat.told() {
            match told {
                Told1::Session(session, update) => {
                    assert_eq!(session, self.session);
                    let heard = self.mirror.update(update.clone());
                    assert!(
                        matches!(heard, Heard::Changed | Heard::Gone),
                        "{heard:?} after {update:#?}"
                    );
                }
                Told1::Host(update) => {
                    assert_eq!(self.host.update(update), Heard::Changed);
                }
                Told1::Outcome(outcome) => {
                    if let Some(view) = self.mirror.view() {
                        self.own.answered(view, &outcome);
                    }
                    self.outcomes.push(outcome);
                }
            }
            if let Some(view) = self.mirror.view() {
                self.own.settle(view);
            }
        }
    }

    pub fn sync(&mut self, server: &Server) {
        self.fetch(server);
        self.hear();
    }

    pub const fn operation(&mut self) -> OperationId {
        self.operations += 1;
        OperationId::from_bytes(self.operations.to_be_bytes())
    }

    /// Ask for something, without anything being sent yet.
    pub fn ask(&mut self, request: &Request) -> OperationId {
        let operation = self.operation();
        self.compat.send(operation, request).unwrap();
        operation
    }

    /// Send what waits and hear the answers, until nothing does.
    pub fn talk(&mut self, server: &mut Server) {
        loop {
            let out = self.compat.outgoing();
            if out.is_empty() {
                break;
            }
            for send in out {
                if let Send1::Command { operation, command } = send {
                    let answer = server.answer(&command);
                    self.compat.answered(operation, answer);
                }
            }
        }
        self.hear();
    }

    /// Ask, and hear what became of it before anything else is read.
    pub fn request(&mut self, server: &mut Server, request: &Request) -> Result<Done, NotDone> {
        let operation = self.ask(request);
        self.talk(server);
        let outcome = self.outcomes.last().expect("an outcome");
        assert_eq!(outcome.operation, operation);
        outcome.result.clone()
    }

    /// The same, for one that is done, with everything read again after it.
    pub fn does(&mut self, server: &mut Server, request: &Request) -> Done {
        let done = self.request(server, request).expect("done");
        self.sync(server);
        self.matches_a_fresh_read();
        done
    }

    /// The stable word of a refusal.
    pub fn refused(&mut self, server: &mut Server, request: &Request) -> String {
        match self.request(server, request) {
            Err(NotDone::Refused(why)) => why.reason,
            other => panic!("not refused: {other:?}"),
        }
    }

    pub const fn view(&self) -> &SessionView {
        self.mirror.view().unwrap()
    }

    /// What was kept up to date is what a read says.
    pub fn matches_a_fresh_read(&mut self) {
        let Some(read) = self.compat.read(self.session) else {
            return;
        };
        let fresh = SessionView::new(read);
        assert_eq!(format!("{:#?}", self.view()), format!("{fresh:#?}"));
        let read = self.compat.read_host().unwrap();
        let fresh = <HostView as phux_client_core::blocks::Followed>::from_read(read);
        assert_eq!(self.host.view().unwrap(), &fresh);
    }

    pub fn tab_of(&self, key: ResourceKey) -> TabKey {
        self.view().tab_of(block(key)).expect("in a tab")
    }

    /// The tabs, each with its blocks.
    pub fn tabs(&self) -> Vec<Vec<BlockKey>> {
        let tabs = self.view().tabs();
        tabs.map(|tab| tab.blocks().collect()).collect()
    }
}
