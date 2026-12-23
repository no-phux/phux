//! One host: its server's memory, its store, its creators, and what the
//! test remembers about it.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use phux_core::block::{
    Alias, Applied, BlockKey, Caller, Command, CreatorGeneration, CreatorName, ExternalId, Filled,
    HostKey, Model, Record, RunId, Session, TabKey,
};
use phux_core::{InstanceId, OperationId, SessionKey, Stamp, Verb};

use super::judge::view::View;
use super::store::Store;

/// Two that register, and one this host never hears from.
pub const CREATORS: [&str; 3] = ["acme.local", "acme.outside", "zeta.unheard-of"];
/// How many of them register.
pub const REGISTER: usize = 2;
pub const IDS: [&str; 6] = ["talk", "board", "log", "mail", "chat", "note"];

/// Every live registration, by creator.
pub type Creators = BTreeMap<CreatorName, BTreeSet<CreatorGeneration>>;

/// A request that was carried out.
pub struct Done {
    pub command: Command,
    pub ask: Ask,
    pub applied: Applied,
    pub before: Rc<View>,
    pub after: Rc<View>,
}

/// A request before it has an id.
#[derive(Debug, Clone)]
pub struct Ask {
    pub caller: Caller,
    pub op: phux_core::block::Op,
    pub filled: Vec<Filled>,
    pub barred: Option<(Verb, Record)>,
}

pub struct Machine {
    pub model: Model,
    pub store: Store,
    pub server: InstanceId,
    /// The last registration of each creator, as stored.
    pub registered: BTreeMap<CreatorName, CreatorGeneration>,
    /// Those here now: one creator may be here more than once.
    pub creators: Creators,
    pub done: Vec<Done>,
    /// Sessions, tabs and blocks that were here once.
    pub gone_sessions: Vec<SessionKey>,
    pub gone_tabs: Vec<TabKey>,
    pub gone_blocks: Vec<BlockKey>,
    /// Every number and run ever given out.
    pub aliases: BTreeMap<Alias, BlockKey>,
    pub runs: BTreeSet<(BlockKey, RunId)>,
    pub memory: std::cell::RefCell<super::judge::memory::Memory>,
}

pub fn ids() -> Vec<(CreatorName, ExternalId)> {
    let mut all = Vec::new();
    for creator in CREATORS {
        for id in IDS {
            all.push((creator.parse().unwrap(), id.parse().unwrap()));
        }
    }
    all
}

impl Machine {
    pub fn new(host: HostKey, intake: SessionKey, server: InstanceId) -> Self {
        let model = Model::new(host, intake, Stamp(1));
        let registered = CREATORS[..REGISTER].iter();
        let registered: BTreeMap<_, _> = registered
            .map(|name| (name.parse::<CreatorName>().unwrap(), CreatorGeneration(2)))
            .collect();
        Self {
            store: Store::of(&model),
            model,
            server,
            creators: registered
                .iter()
                .map(|(name, last)| (name.clone(), [*last].into()))
                .collect(),
            registered,
            done: Vec::new(),
            gone_sessions: Vec::new(),
            gone_tabs: Vec::new(),
            gone_blocks: Vec::new(),
            aliases: BTreeMap::new(),
            runs: BTreeSet::new(),
            memory: std::cell::RefCell::default(),
        }
    }

    pub const fn host(&self) -> HostKey {
        self.model.host()
    }

    pub fn view(&self) -> View {
        View::of(&self.model, &ids())
    }

    pub fn sessions(&self) -> Vec<SessionKey> {
        // Intake last, so a small pick is a session someone made.
        let (intake, mut made): (Vec<_>, Vec<_>) = self
            .model
            .sessions()
            .map(|session| session.key)
            .partition(|key| *key == self.model.intake());
        made.extend(intake);
        made
    }

    pub fn tabs(&self) -> Vec<TabKey> {
        self.model.tabs().map(|tab| tab.key).collect()
    }

    pub fn blocks(&self) -> Vec<BlockKey> {
        self.model.blocks().map(|block| block.key).collect()
    }

    pub fn closes(&self) -> Vec<OperationId> {
        self.model.closes().map(|close| close.close).collect()
    }

    pub fn session(&self, key: SessionKey) -> Option<&Session> {
        self.model.session(key)
    }

    /// Register a creator again, beside the registrations it has or in their
    /// place. Its number is stored, so it never repeats.
    pub fn register(&mut self, creator: usize, beside: bool) {
        let name: CreatorName = CREATORS[creator].parse().unwrap();
        let generation = self.registered.entry(name.clone()).or_default();
        *generation = generation.next();
        let live = self.creators.entry(name).or_default();
        if !beside {
            live.clear();
        }
        live.insert(*generation);
    }

    /// Remember what left.
    pub fn bury(&mut self, before: &View, after: &View) {
        let sessions = before.sessions.keys();
        self.gone_sessions
            .extend(sessions.filter(|key| !after.sessions.contains_key(key)));
        let tabs = before.tabs.keys();
        self.gone_tabs
            .extend(tabs.filter(|key| !after.tabs.contains_key(key)));
        let blocks = before.blocks.keys();
        self.gone_blocks
            .extend(blocks.filter(|key| !after.blocks.contains_key(key)));
    }
}
