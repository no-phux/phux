//! From small numbers to a real request, resolved against one host.

use phux_core::block::{
    Attribution, Block, BlockKey, BlockRef, Caller, Claim, CloseTarget, CreatorGeneration,
    CreatorName, EndsWith, Evidence, Facts, Filled, FlavorRef, HostKey, LayoutNode, NewBlock,
    NewStack, NewTab, OnEnd, OutsideKind, Party, PlaceAt, Reach, Record, Registered, Role,
    RunState, Share, StartNow, Why,
};
use phux_core::{Actor, PrincipalId, SessionKey, Verb};

use super::machine::{CREATORS, IDS, Machine};
use super::step::{Acts, At, New, Pick, Start, Tab, Target, Voice, Who, Word};

const FACTS: Facts = Facts {
    placeable: true,
    needs_binding: false,
    can_be_bound_to: true,
    can_run_again: true,
    controllable: true,
    ends_with: EndsWith::Server,
    holds_server: true,
    converses: false,
};

/// What a creator may declare: something that runs here, something that runs
/// elsewhere, one with nothing to show, one that needs a parent, and what is
/// assumed of a creator nobody has met.
pub const fn facts(n: u8) -> Facts {
    match n {
        0 => FACTS,
        1 => Facts {
            can_run_again: false,
            converses: true,
            ends_with: EndsWith::Itself,
            ..FACTS
        },
        2 => Facts {
            placeable: false,
            ends_with: EndsWith::Creator,
            ..FACTS
        },
        3 => Facts {
            needs_binding: true,
            can_be_bound_to: false,
            ..FACTS
        },
        _ => Facts::UNSEEN,
    }
}

/// A session's, tab's or block's name. Zero is one nobody may use.
pub fn name(n: u8) -> String {
    match n {
        0 => " ".to_owned(),
        1 => "work".to_owned(),
        n => format!("work{n}"),
    }
}

pub fn part(n: u16) -> Share {
    Share::new(n).unwrap()
}

fn principal(principal: PrincipalId) -> Caller {
    Caller {
        actor: Actor {
            principal,
            client: Some("tui".to_owned()),
            on_behalf_of: None,
        },
        ..Caller::server()
    }
}

/// Another host, asking for something here.
pub fn relayed(by: HostKey) -> Caller {
    Caller {
        evidence: Evidence::Relayed { by },
        ..principal(PrincipalId::Credential(format!("host {by}")))
    }
}

impl Machine {
    pub fn caller(&self, who: Who) -> Caller {
        let owner = principal(PrincipalId::Owner);
        match who {
            Who::Owner => owner,
            Who::Device(n) => principal(PrincipalId::Credential(format!("device{n}"))),
            Who::Block(pick) => {
                let block = pick.of(&self.blocks(), &[]);
                let block = block.and_then(|key| self.model.block(key));
                let here = block.filter(|block| block.home == phux_core::block::Home::Here);
                Caller {
                    block: here.map(|block| self.here(block.key)),
                    label: here.and_then(|block| block.name.clone()),
                    ..owner
                }
            }
            Who::Delegate => {
                let mut caller = principal(PrincipalId::Credential("robot".to_owned()));
                caller.actor.on_behalf_of = Some(PrincipalId::Owner);
                caller
            }
        }
    }

    /// The creator of a block, or of what still runs of one that is gone.
    pub fn maker_of(&self, key: BlockKey) -> CreatorName {
        let mut stops = self.model.stops();
        let stop = stops.find(|stop| stop.block == key);
        let block = self.model.block(key).map(|block| &block.made_by.creator);
        let known = block.or_else(|| stop.map(|stop| &stop.creator));
        known.map_or_else(|| CREATORS[0].parse().unwrap(), Clone::clone)
    }

    /// Who says something about the work of `creator`. One that is not here
    /// can only be heard from its earlier registration.
    pub fn voice(&self, voice: Voice, creator: &CreatorName, client: Who) -> Caller {
        let other = CREATORS.map(|name| name.parse().unwrap());
        let other = other.iter().find(|name| *name != creator).unwrap();
        let speaks = |name: &CreatorName, generation| Caller {
            creator: Some(Registered {
                name: name.clone(),
                generation,
            }),
            ..principal(PrincipalId::Credential(name.to_string()))
        };
        let last = self.registered.get(creator).copied();
        match voice {
            Voice::Creator => {
                let here = self.creators.get(creator);
                let newest = here.and_then(|live| live.last());
                newest.map_or_else(Caller::server, |generation| speaks(creator, *generation))
            }
            Voice::Sibling => {
                let here = self.creators.get(creator);
                let oldest = here.and_then(|live| live.first());
                oldest.map_or_else(Caller::server, |generation| speaks(creator, *generation))
            }
            Voice::Server => Caller::server(),
            Voice::Earlier => {
                let last = last.unwrap_or_default().get();
                let live = self.creators.get(creator);
                let is_live =
                    |n: &u64| live.is_some_and(|live| live.contains(&CreatorGeneration(*n)));
                let gone = (0..=last).rev().find(|n| !is_live(n));
                speaks(creator, CreatorGeneration(gone.unwrap_or_default()))
            }
            Voice::OtherCreator => {
                let generation = self
                    .creators
                    .get(other)
                    .and_then(|live| live.last().copied());
                speaks(other, generation.unwrap_or_default())
            }
            Voice::Client => self.caller(client),
        }
    }

    const fn block_ref(host: HostKey, block: BlockKey) -> BlockRef {
        BlockRef { host, block }
    }

    pub const fn here(&self, block: BlockKey) -> BlockRef {
        Self::block_ref(self.host(), block)
    }

    /// A block as a reference to the host it runs on.
    pub fn reference(&self, key: BlockKey) -> BlockRef {
        let home = self.model.block(key).map(|block| &block.home);
        match home {
            Some(phux_core::block::Home::On(host)) => Self::block_ref(*host, key),
            _ => self.here(key),
        }
    }

    pub fn a_session(&self, pick: Pick) -> Option<SessionKey> {
        pick.of(&self.sessions(), &self.gone_sessions)
    }

    pub fn a_tab(&self, pick: Pick) -> Option<phux_core::block::TabKey> {
        pick.of(&self.tabs(), &self.gone_tabs)
    }

    pub fn a_block(&self, pick: Pick) -> Option<BlockKey> {
        pick.of(&self.blocks(), &self.gone_blocks)
    }

    /// The block a creator speaks about. Seldom anything but one that is
    /// starting is worth asking for again, or one that is going worth proving.
    pub fn to_ask_for(&self, pick: Pick, word: Word) -> Option<BlockKey> {
        let fits = |row: &&phux_core::block::Block| {
            let state = row.run.as_ref().map(|run| run.state);
            let starting = state == Some(RunState::Starting);
            match word {
                Word::Again => starting,
                Word::Proved => !starting && state.is_some_and(RunState::may_be_running),
                _ => true,
            }
        };
        let fit: Vec<_> = self.model.blocks().filter(fits).map(|b| b.key).collect();
        if matches!(word, Word::Again | Word::Proved) && !fit.is_empty() {
            return pick.of(&fit, &[]);
        }
        self.a_block(pick)
    }

    /// One in a tab, or in the same tab as another.
    pub fn a_placed(&self, pick: Pick, with: Option<BlockKey>) -> Option<BlockKey> {
        let with = with.and_then(|key| self.model.tab_of(key));
        let tabs = self.model.tabs();
        let tabs = tabs.filter(|tab| with.is_none_or(|with| with.key == tab.key));
        let blocks: Vec<_> = tabs.flat_map(phux_core::block::Tab::blocks).collect();
        pick.of(&blocks, &self.gone_blocks)
    }

    pub fn a_target(&self, target: Target) -> Option<CloseTarget> {
        Some(match target {
            Target::Block(pick) => CloseTarget::Block(self.a_block(pick)?),
            Target::Tab(pick) => CloseTarget::Tab(self.a_tab(pick)?),
            Target::Session(pick) => CloseTarget::Session(self.a_session(pick)?),
        })
    }

    pub fn barred(&self, verb: u8, target: Target) -> Option<(Verb, Record)> {
        let verb = [Verb::Terminate, Verb::Organize, Verb::Create][usize::from(verb) % 3];
        let record = match self.a_target(target)? {
            CloseTarget::Block(key) => Record::Block(key),
            CloseTarget::Tab(key) => Record::Tab(key),
            CloseTarget::Session(key) => Record::Session(key),
        };
        Some((verb, record))
    }

    /// Where something goes. `with` is the block it belongs to, if any.
    pub fn place(&self, at: &At, with: Option<BlockKey>) -> Option<PlaceAt> {
        let session_of = |key| self.model.block(key).map(|block: &Block| block.session);
        let own = || {
            let own = with.and_then(session_of);
            own.or_else(|| self.sessions().first().copied())
        };
        let session = |pick: &Option<Pick>| pick.map_or_else(own, |pick| self.a_session(pick));
        Some(match at {
            At::NewTab(pick, index) => PlaceAt::NewTab {
                session: session(pick)?,
                index: index.map(u16::from),
                name: None,
            },
            At::Beside(pick, side, share) => PlaceAt::Beside {
                block: self.a_placed(*pick, None)?,
                side: *side,
                share: share.map(part),
            },
            At::Stack(pick) => PlaceAt::Stack {
                with: self.a_placed(*pick, None)?,
            },
            At::Edge(pick, side) => PlaceAt::Edge {
                tab: self.a_tab(*pick)?,
                side: *side,
                share: None,
            },
            At::InsteadOf(pick) => {
                let unmatched = self
                    .model
                    .blocks()
                    .filter(|block| matches!(block.home, phux_core::block::Home::Unmatched { .. }));
                let unmatched: Vec<_> = unmatched.map(|block| block.key).collect();
                PlaceAt::InsteadOf {
                    block: pick
                        .of(&unmatched, &self.gone_blocks)
                        .or_else(|| self.a_block(*pick))?,
                }
            }
            At::Off(pick, why) => PlaceAt::Detached {
                session: session(pick)?,
                why: match why {
                    0 => Why::NotPlaced,
                    1 => Why::Hidden,
                    2 => Why::NoView,
                    _ => Why::Popup {
                        client: "tui".to_owned(),
                    },
                },
            },
            At::With(pick) => {
                let block = match pick {
                    Some(pick) => self.a_block(*pick)?,
                    None => with?,
                };
                PlaceAt::Detached {
                    session: session_of(block).unwrap_or_else(|| self.model.intake()),
                    why: Why::ShownWith { block },
                }
            }
        })
    }

    pub fn acts(&self, acts: Acts, creator: &str) -> Option<Role> {
        let party = match acts {
            Acts::Default => return None,
            Acts::Unknown => return Some(Role::Unknown),
            Acts::Shared => return Some(Role::Shared),
            Acts::For(pick) => pick
                .of(&self.blocks(), &self.gone_blocks)
                .map_or_else(|| ada(creator), |key| Party::Block(self.reference(key))),
        };
        let label = Some("someone".to_owned());
        Some(Role::One(Claim { party, label }))
    }

    /// A block as its opener describes it, and what the server adds.
    pub fn new_block(&self, new: &New, caller: &Caller) -> (NewBlock, Filled) {
        let creator = CREATORS[usize::from(new.maker) % CREATORS.len()];
        let runs_in = new.runs_in.and_then(|pick| self.a_block(pick));
        // An announcement needs an id; one without gets one few others have.
        let own = matches!(new.start, Start::Already).then(|| IDS[3 + self.done.len() % 3]);
        let id = new.id.map(|n| IDS[usize::from(n) % 3]).or(own);
        // Nobody can start what only an absent creator could; it is saved.
        let away = creator == CREATORS[2] && matches!(new.start, Start::Yes);
        let block = NewBlock {
            key: None,
            borrow: false,
            made_by: FlavorRef {
                creator: creator.parse().unwrap(),
                flavor: "plain".parse().unwrap(),
                from: None,
                base: None,
            },
            name: new.name.map(name),
            options_digest: [7; 32],
            on_end: if new.keep { OnEnd::Keep } else { OnEnd::Remove },
            bound_to: new.bound.and_then(|pick| self.a_block(pick)),
            runs_in: runs_in.map(|key| self.reference(key)),
            acts_for: self.acts(new.acts, creator),
            parent: None,
            reach: reach(new.private),
            external: id.map(|id| id.parse().unwrap()),
            start: match new.start {
                Start::Yes if !away => StartNow::Yes,
                Start::Yes | Start::Later => StartNow::Later,
                Start::Already => StartNow::AlreadyRunning,
            },
            notices: None,
        };
        let announced = matches!(new.start, Start::Already);
        let started_by = if announced {
            outside(creator)
        } else {
            caller.attribution()
        };
        let facts = facts(new.facts);
        (block, Filled { facts, started_by })
    }

    pub fn new_tab(&self, tab: &Tab, caller: &Caller, filled: &mut Vec<Filled>) -> NewTab {
        let mut stacks = tab.stacks.iter().map(|stack| {
            let blocks: Vec<_> = stack
                .iter()
                .map(|new| {
                    let (block, more) = self.new_block(new, caller);
                    filled.push(more);
                    block
                })
                .collect();
            let front = u16::from(tab.front).min(u16::try_from(blocks.len() - 1).unwrap());
            LayoutNode::Leaf(NewStack { blocks, front })
        });
        let first = stacks.next().unwrap();
        let layout = stacks.fold(first, |left, right| {
            LayoutNode::split(phux_core::block::Axis::Row, part(3000), left, right)
        });
        NewTab {
            name: tab.name.map(name),
            locked: tab.locked,
            layout,
        }
    }
}

pub const fn reach(private: bool) -> Reach {
    if private {
        Reach::OwnerOnly
    } else {
        Reach::Granted
    }
}

fn ada(creator: &str) -> Party {
    Party::Outside {
        creator: creator.parse().unwrap(),
        id: "ada".parse().unwrap(),
        kind: OutsideKind::Person.into(),
    }
}

/// Someone only the creator knows.
fn outside(creator: &str) -> Attribution {
    let creator: CreatorName = creator.parse().unwrap();
    Attribution {
        party: ada(creator.as_str()).into(),
        evidence: Evidence::Vouched { by: creator }.into(),
        label: Some("Ada".to_owned()),
    }
}
