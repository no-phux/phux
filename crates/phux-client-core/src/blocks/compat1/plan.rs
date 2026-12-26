//! A request as what 1.x can do, one step after another.

use phux_core::block::{BlockKey, CloseTarget, Op, PlaceAt, RunId, TabKey};
use phux_core::{OperationId, Revision, SessionKey};
use phux_protocol::caps::{ServerFeature, ServerFeatureExt, ServerFeatureExt2};
use phux_protocol::ids::{ActivationId, ResourceId, ResourceKind};
use phux_protocol::wire::frame::{
    CreatePlacement, ExitPolicy, LaunchMode, LaunchSpec, OrgFilter, SessionLifetime as Lifetime,
    TerminateMode,
};

use super::Compat1;
use super::answer::{no_block, not_found, not_here, tab_locked};
use super::edit::Edit;
use crate::blocks::outcome::Refused;
use crate::blocks::request::Request;

/// One thing 1.x can do.
#[derive(Debug, Clone)]
pub(super) enum Step {
    /// Change the tabs of a session.
    Edit(SessionKey, Edit),
    /// Move blocks to another session.
    Move(Vec<BlockKey>, SessionKey),
    Create(Box<NewPane>),
    Session {
        name: String,
        lifetime: Lifetime,
        attrs: Vec<(String, String)>,
        launch: Option<Box<LaunchSpec>>,
        /// Find the one with this name if there is one.
        ensure: bool,
    },
    Rename(SessionKey, String),
    Lifetime(SessionKey, Lifetime),
    Project(SessionKey, Option<String>),
    Accept(SessionKey, Revision),
    Lock(TabKey, bool),
    Name(BlockKey, Option<String>),
    Stop(BlockKey, RunId, TerminateMode),
    RunAgain(BlockKey, Revision),
    Undo(OperationId),
    /// Close what runs, at once.
    Close(Vec<ResourceId>),
    /// The same, one that is no terminal of this host.
    CloseOne(ResourceId),
    /// Drop the record of what does not run.
    Remove(BlockKey),
    Hold(Hold),
    Reopen(Option<OperationId>),
    EndSession(SessionKey),
    /// Only when nothing is in it.
    DropSession(SessionKey),
    /// Read the records again before the next step.
    Read(OrgFilter),
}

/// A block to make.
#[derive(Debug, Clone)]
pub(super) struct NewPane {
    pub(super) session: SessionKey,
    pub(super) kind: ResourceKind,
    pub(super) launch: LaunchSpec,
    pub(super) name: Option<String>,
    pub(super) on_exit: ExitPolicy,
    pub(super) mode: LaunchMode,
    /// Where 1.x can put it at once.
    pub(super) placement: Option<CreatePlacement>,
    /// Where it goes afterwards otherwise.
    pub(super) then: Option<PlaceAt>,
    pub(super) locked: bool,
}

/// A close that can be undone.
#[derive(Debug, Clone)]
pub(super) struct Hold {
    pub(super) target: CloseTarget,
    pub(super) session: SessionKey,
    pub(super) panes: Vec<(BlockKey, ResourceId)>,
    pub(super) grace_ms: u32,
}

mod close;
mod open;
use open::{only_block, wire_lifetime};

type Steps = Result<Vec<Step>, Box<Refused>>;

impl Compat1 {
    /// What to do for a request.
    pub(super) fn plan(&self, request: &Request) -> Steps {
        let options = request.options();
        let one = |step| Ok(vec![step]);
        match request.op() {
            Op::Open { block, at, on } => self.open_block(block, options, at, *on, false),
            Op::TabOpen {
                session,
                index,
                tab,
            } => {
                let block = only_block(tab)?;
                let at = PlaceAt::NewTab {
                    session: *session,
                    index: *index,
                    name: tab.name.clone(),
                };
                self.open_block(block, options, &at, None, tab.locked)
            }
            Op::SessionCreate {
                name,
                lifetime,
                attrs,
                tabs,
            } => one(self.make_session(name, *lifetime, attrs, tabs, options, false)?),
            Op::SessionEnsure {
                name,
                lifetime,
                attrs,
                tabs,
            } => {
                self.needs(self.has2(ServerFeatureExt2::SessionEnsure))?;
                one(self.make_session(name, *lifetime, attrs, tabs, options, true)?)
            }
            Op::SessionRename { session, name } => one(Step::Rename(*session, name.clone())),
            Op::SessionSetLifetime { session, lifetime } => {
                one(Step::Lifetime(*session, wire_lifetime(*lifetime)))
            }
            Op::SessionSetProject { session, project } => {
                self.needs(self.has(ServerFeatureExt::SessionProject))?;
                one(Step::Project(*session, project.clone()))
            }
            Op::SessionAccept { session, expected } => one(Step::Accept(*session, *expected)),
            Op::TabRename { tab, name } => {
                one(Step::Edit(self.tab(*tab)?, Edit::Name(*tab, name.clone())))
            }
            Op::TabLock { tab, locked } => {
                self.needs(self.has(ServerFeatureExt::TabLock))?;
                one(Step::Lock(*tab, *locked))
            }
            Op::TabMove { tab, to, index } => self.move_tab(*tab, *to, *index),
            Op::Place { block, at } => self.place(*block, at),
            Op::Swap { a, b } => {
                let session = self.at(*a)?;
                self.needs(self.at(*b)? == session)?;
                one(Step::Edit(session, Edit::Swap(*a, *b)))
            }
            Op::SetDivider {
                between: (a, b),
                share,
            } => one(Step::Edit(self.at(*a)?, Edit::Divider(*a, *b, *share))),
            Op::SetFront { block } => {
                self.needs(self.has(ServerFeatureExt::SlotTabs))?;
                one(Step::Edit(self.at(*block)?, Edit::Front(*block)))
            }
            Op::BlockRename { block, name, .. } => {
                self.own(*block)?;
                one(Step::Name(*block, name.clone()))
            }
            Op::StopRun { block, run, force } => {
                let mode = if *force {
                    TerminateMode::Force
                } else {
                    TerminateMode::Graceful
                };
                one(Step::Stop(*block, *run, mode))
            }
            Op::RunAgain {
                block,
                expected,
                options_digest,
            } => {
                self.needs(options_digest.is_none())?;
                self.needs(self.has2(ServerFeatureExt2::ArchivedLaunchAdmission))?;
                one(Step::RunAgain(*block, *expected))
            }
            Op::Close {
                target,
                undo_for_ms,
                only_if_empty,
                ..
            } => self.close(*target, *undo_for_ms, *only_if_empty),
            Op::UndoClose { close } => {
                self.needs(self.has2(ServerFeatureExt2::UndoClose))?;
                one(Step::Reopen(*close))
            }
            Op::Undo { original } => one(Step::Undo(*original)),
            _ => Err(not_here()),
        }
    }

    /// Refuse what this server can't do.
    fn needs(&self, can: bool) -> Result<(), Box<Refused>> {
        debug_assert!(self.server.is_some(), "only asked while connected");
        if can { Ok(()) } else { Err(not_here()) }
    }

    fn has(&self, feature: ServerFeatureExt) -> bool {
        let server = self.server.as_ref();
        server.is_some_and(|server| server.ext.contains(feature))
    }

    fn has2(&self, feature: ServerFeatureExt2) -> bool {
        let server = self.server.as_ref();
        server.is_some_and(|server| server.ext2.contains(feature))
    }

    /// The session a block is in, one of another host too.
    fn at(&self, block: BlockKey) -> Result<SessionKey, Box<Refused>> {
        let own = self.session_of(block);
        let mut sessions = self.sessions.keys().copied();
        let found = own.or_else(|| {
            sessions.find(|session| {
                let layout = self.layout(*session);
                layout.is_some_and(|layout| layout.entry(block).is_some())
            })
        });
        found.ok_or_else(|| no_block(block))
    }

    /// Refuse a block that has no record here.
    fn own(&self, block: BlockKey) -> Result<(), Box<Refused>> {
        self.at(block)?;
        self.needs(self.resources.contains_key(&block))
    }

    /// The session a tab is in.
    pub(super) fn tab(&self, tab: TabKey) -> Result<SessionKey, Box<Refused>> {
        let mut sessions = self.sessions.keys().copied();
        let found = sessions.find(|session| {
            let layout = self.layout(*session);
            layout.is_some_and(|layout| layout.find(tab).is_some())
        });
        found.ok_or_else(|| not_found("that tab is gone"))
    }

    fn target(&self, at: &PlaceAt) -> Result<SessionKey, Box<Refused>> {
        match at {
            PlaceAt::NewTab { session, .. } | PlaceAt::Detached { session, .. } => Ok(*session),
            PlaceAt::Beside { block, .. } => self.at(*block),
            PlaceAt::Stack { with } => {
                self.needs(self.has(ServerFeatureExt::SlotTabs))?;
                self.at(*with)
            }
            PlaceAt::Edge { tab, .. } => self.tab(*tab),
            PlaceAt::InsteadOf { .. } => Err(not_here()),
        }
    }

    fn place(&self, block: BlockKey, at: &PlaceAt) -> Steps {
        let (from, to) = (self.at(block)?, self.target(at)?);
        let edit = Step::Edit(to, Edit::Place(block, at.clone()));
        if from == to {
            return Ok(vec![edit]);
        }
        self.own(block)?;
        Ok(vec![Step::Move(vec![block], to), edit])
    }

    fn move_tab(&self, tab: TabKey, to: SessionKey, index: u16) -> Steps {
        let from = self.tab(tab)?;
        if from == to {
            return Ok(vec![Step::Edit(to, Edit::Order(tab, index))]);
        }
        let layout = self.layout(from).ok_or_else(not_here)?;
        let at = layout.find(tab).map(|at| &layout.groups[at]);
        let group = at.ok_or_else(|| not_found("that tab is gone"))?;
        if group.locked {
            return Err(tab_locked(tab));
        }
        let blocks: Vec<_> = group.layout.blocks().collect();
        // One of another host has no record to move.
        self.needs(
            blocks
                .iter()
                .all(|block| self.resources.contains_key(block)),
        )?;
        let edit = Edit::Bring {
            name: group.name.clone(),
            index,
            layout: group.layout.clone(),
        };
        Ok(vec![Step::Move(blocks, to), Step::Edit(to, edit)])
    }

    /// Whether kills keep an emptied session on a server that has two kinds.
    pub(super) fn closes_tabs(&self) -> bool {
        let server = self.server.as_ref();
        server.is_some_and(|server| server.features.contains(ServerFeature::CloseTabResources))
    }

    pub(super) fn keys_kills(&self) -> bool {
        let server = self.server.as_ref();
        server.is_some_and(|server| server.features.contains(ServerFeature::KeyedSignal))
    }

    /// The run 1.x means by a number.
    pub(super) fn activation(&self, block: BlockKey, run: RunId) -> Option<ActivationId> {
        let run_1 = self.resources.get(&block)?.activation.as_ref()?.id;
        (RunId(run_1.get()).max(RunId::FIRST) == run).then_some(run_1)
    }
}
