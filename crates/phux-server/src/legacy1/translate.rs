//! Asks the model for what a 1.x request did, in the model's own requests.
//!
//! One 1.x request may take several. They run on a copy, so it stays all or
//! nothing. Keys, and what a layout became, come from the 1.x records.

use phux_core::block::{
    ArrangedTab, CloseTarget, LayoutNode, Model, NewBlock, NewStack, NewTab, Op, PlaceAt, Reach,
    Side, StartNow, Tab, TabKey,
};
use phux_core::{
    CreatePlacement, Created, Delta, LaunchSpec, Op as Old, Reply, Resource, ResourceKey,
    SessionKey, SessionLifetime, SplitDir, TerminateMode,
};
use sha2::{Digest, Sha256};

use super::given::{Asker, GENERATION};
use super::take::{Layout, Reader, block_key, outcome, run_id, share, why};
use super::{Off, Step};

/// The model after `step`, as its own rules have it.
///
/// Every 1.x request is named: a new one does not compile until someone says
/// what it means.
pub(super) fn translate(model: &Model, step: &Step<'_>) -> Result<Model, Off> {
    let mut work = Work {
        step,
        read: Reader { org: step.org },
        model: model.clone(),
        asker: Asker::new(step.org.instance(), step.now),
    };
    match step.op {
        Old::SessionCreate { .. } | Old::SessionEnsure { .. } => work.new_session()?,
        Old::SessionRename { session, name } => {
            let name = name.clone();
            let session = *session;
            work.on(session, |session| Op::SessionRename { session, name })?;
        }
        Old::SessionSetProject { session, project } => {
            let project = project.clone();
            work.on(*session, |session| Op::SessionSetProject {
                session,
                project,
            })?;
        }
        Old::SessionSetLifetime { session, lifetime } => work.set_lifetime(*session, *lifetime)?,
        Old::InboxResolve { session, .. } => {
            let expected = work.model.session(*session).map(|row| row.revision);
            if let Some(expected) = expected {
                work.ask(Op::SessionAccept {
                    session: *session,
                    expected,
                })?;
            }
        }
        Old::ResourceCreate { placement, .. } => work.new_block(placement.as_ref())?,
        Old::ArrangementReplace { owner, .. } => {
            if let phux_core::ArrangementOwner::Session(session) = owner {
                work.arrange(*session)?;
            }
        }
        Old::ResourceRename { resource, name } => work.ask(Op::BlockRename {
            block: block_key(*resource),
            name: name.clone(),
        })?,
        Old::ResourceTerminate {
            resource,
            activation,
            mode,
        } => work.ask(Op::StopRun {
            block: block_key(*resource),
            run: run_id(*activation),
            force: *mode == TerminateMode::Force,
        })?,
        Old::ResourceRelaunch {
            resource, launch, ..
        } => work.run_again(*resource, launch.as_ref())?,
        Old::ActivationStarted {
            resource,
            activation,
            proc,
        } => work.ask(Op::RunStarted {
            block: block_key(*resource),
            run: run_id(*activation),
            generation: GENERATION,
            proc: *proc,
        })?,
        Old::ActivationEnded { resource, .. } => work.ended(*resource)?,
        Old::ActivationLost {
            resource,
            activation,
        } => work.ask(Op::RunLost {
            block: block_key(*resource),
            run: run_id(*activation),
        })?,
        Old::ResourceLaunchReported {
            resource,
            activation,
            launch,
        } => work.ask(Op::RunSaved {
            block: block_key(*resource),
            run: run_id(*activation),
            digest: Some(digest(launch)),
        })?,
        // 1.x is about to change what these do, in `fix/stop-losing-work`.
        Old::SessionDelete { .. }
        | Old::SessionKill { .. }
        | Old::ResourceMove { .. }
        | Old::ResourceMoveMany { .. }
        | Old::OrganizationUndo { .. }
        | Old::ResourceRemove { .. }
        | Old::ArrangementLock { .. } => return Err(Off::NotTranslated),
    }
    Ok(work.model)
}

struct Work<'a> {
    step: &'a Step<'a>,
    read: Reader<'a>,
    model: Model,
    asker: Asker,
}

impl Work<'_> {
    fn ask(&mut self, op: Op) -> Result<(), Off> {
        self.ask_with(op, None, &[])
    }

    fn ask_with(&mut self, op: Op, new: Option<&Resource>, keys: &[[u8; 16]]) -> Result<(), Off> {
        let facts = new.map(|new| self.read.facts(new));
        let asked = self.asker.ask(&mut self.model, op, facts, keys);
        asked.map_err(|refused| {
            let (op, why) = *refused;
            Off::Refused {
                op: Box::new(op),
                why: Box::new(why),
            }
        })
    }

    /// Ask about a session, if the model has it: one with nothing in it that
    /// the model could hold is not there.
    fn on(&mut self, session: SessionKey, op: impl FnOnce(SessionKey) -> Op) -> Result<(), Off> {
        if self.model.session(session).is_none() {
            return Ok(());
        }
        self.ask(op(session))
    }

    fn set_lifetime(&mut self, session: SessionKey, lifetime: SessionLifetime) -> Result<(), Off> {
        if self.read.holds(session) && self.model.session(session).is_none() {
            return self.make_session(session, None);
        }
        // To 1.x it was empty. The model counts what it shows from elsewhere.
        let remote = self.model.blocks_of(session).next().is_some();
        if self.read.org.session(&session).is_none() && remote {
            return self.on(session, |session| Op::Close {
                target: CloseTarget::Session(session),
                undo_for_ms: 0,
                only_if_empty: true,
                force: false,
            });
        }
        self.on(session, |session| Op::SessionSetLifetime {
            session,
            lifetime,
        })
    }

    /// What 1.x made for this request.
    fn made(&self) -> Created {
        let receipt = self.step.transition.receipt.as_ref();
        match receipt.map(|receipt| receipt.reply) {
            Some(Reply::Ok { created, .. } | Reply::Accepted { created }) => created,
            Some(Reply::Ensured { session, .. }) => Created {
                session: Some(session),
                resource: self.new_resource(),
                arrangement: None,
                entry: None,
            },
            None => Created {
                session: None,
                resource: None,
                arrangement: None,
                entry: None,
            },
        }
    }

    /// The resource this request stored. An ensured session's answer does not
    /// name it.
    fn new_resource(&self) -> Option<ResourceKey> {
        let deltas = self.step.transition.deltas.iter();
        let mut stored = deltas.filter_map(|delta| match delta {
            Delta::PutResource(row) => Some(row.key),
            _ => None,
        });
        stored.next()
    }

    fn new_session(&mut self) -> Result<(), Off> {
        let made = self.made();
        let new = made.resource.and_then(|key| self.read.org.resource(&key));
        if let Some(session) = made.session {
            self.make_session(session, new)?;
        }
        Ok(())
    }

    /// Make a session with its first block. One that is bound to a block
    /// elsewhere goes there, and one with nothing to show gets no tab.
    fn make_session(&mut self, key: SessionKey, first: Option<&Resource>) -> Result<(), Off> {
        let layout = self.layout(key);
        let shown = first.filter(|first| {
            let first = block_key(first.key);
            layout
                .tabs
                .iter()
                .any(|tab| tab.blocks().any(|b| b == first))
        });
        let row = self.read.session(key, &[]);
        if row.as_ref().is_some_and(|row| row.awaiting) {
            return Err(Off::NoRequest);
        }
        if let Some(row) = row {
            let tab = shown.map(|first| NewTab {
                name: None,
                locked: false,
                layout: LayoutNode::Leaf(NewStack {
                    blocks: vec![self.described(first)],
                    front: 0,
                }),
            });
            let lifetime = if shown.is_some() {
                row.lifetime
            } else {
                SessionLifetime::Persistent
            };
            let mut keys = vec![*key.as_bytes()];
            keys.extend(layout.tabs.iter().map(|tab| *tab.key.as_bytes()));
            let op = Op::SessionCreate {
                name: row.name,
                lifetime,
                attrs: row.attrs.known,
                tabs: tab.into_iter().collect(),
            };
            self.ask_with(op, shown, &keys)?;
        }
        if let Some(first) = first.filter(|_| shown.is_none()) {
            self.open(first, None)?;
        }
        self.settle_lifetime(key)
    }

    /// Make a session that starts with nothing, until something is in it.
    fn make_empty(&mut self, key: SessionKey) -> Result<(), Off> {
        let Some(row) = self.read.session(key, &[]) else {
            return Ok(());
        };
        if row.awaiting {
            return Err(Off::NoRequest);
        }
        let op = Op::SessionCreate {
            name: row.name,
            lifetime: SessionLifetime::Persistent,
            attrs: row.attrs.known,
            tabs: Vec::new(),
        };
        self.ask_with(op, None, &[*key.as_bytes()])
    }

    fn settle_lifetime(&mut self, key: SessionKey) -> Result<(), Off> {
        let want = self.read.session(key, &[]).map(|row| row.lifetime);
        let is = self.model.session(key).map(|row| row.lifetime);
        let (Some(lifetime), Some(_)) = (want.filter(|_| want != is), is) else {
            return Ok(());
        };
        self.on(key, |session| Op::SessionSetLifetime { session, lifetime })
    }

    fn tabs(&self, session: SessionKey) -> Vec<Tab> {
        let row = self.model.session(session);
        let keys = row.map_or(&[][..], |row| &row.tabs).iter();
        keys.filter_map(|key| self.model.tab(*key).cloned())
            .collect()
    }

    fn lock(&mut self, tab: TabKey, locked: bool) -> Result<(), Off> {
        self.ask(Op::TabLock { tab, locked })
    }

    fn new_block(&mut self, placement: Option<&CreatePlacement>) -> Result<(), Off> {
        let new = self.made().resource;
        let Some(new) = new.and_then(|key| self.read.org.resource(&key)) else {
            return Ok(());
        };
        let session = self.read.session_of(new);
        if self.model.session(session).is_none() {
            self.make_empty(session)?;
        }
        self.place_new(new, session, placement)?;
        self.settle_lifetime(session)
    }

    fn place_new(
        &mut self,
        new: &Resource,
        session: SessionKey,
        placement: Option<&CreatePlacement>,
    ) -> Result<(), Off> {
        let Some(placement) = placement else {
            return self.open(new, None);
        };
        let layout = self.layout(session);
        let key = block_key(new.key);
        let tab = layout
            .tabs
            .iter()
            .find(|tab| tab.blocks().any(|b| b == key));
        let Some(tab) = tab else {
            return self.open(new, None);
        };
        // With something left out, what 1.x put it beside may not be where
        // the model has it.
        if layout.left_out {
            self.open(new, None)?;
            return self.arrange(session);
        }
        let at = match placement {
            CreatePlacement::NewGroup => PlaceAt::NewTab {
                session,
                index: None,
                name: None,
            },
            CreatePlacement::Beside {
                resource,
                dir,
                ratio,
                ..
            } => PlaceAt::Beside {
                block: block_key(*resource),
                side: match dir {
                    SplitDir::Horizontal => Side::Right,
                    SplitDir::Vertical => Side::Below,
                },
                share: Some(share(*ratio)),
            },
        };
        self.open(new, Some((at, tab)))
    }

    fn described(&self, new: &Resource) -> NewBlock {
        let row = self.read.block(new);
        NewBlock {
            key: Some(row.key),
            made_by: row.made_by.known,
            name: row.name,
            options_digest: new.launch.as_ref().map_or([0; 32], digest),
            on_end: row.on_end,
            bound_to: row.bound_to,
            runs_in: row.runs_in,
            acts_for: None,
            reach: Reach::Granted,
            external: None,
            borrow: false,
            start: if row.run.is_some() {
                StartNow::Yes
            } else {
                StartNow::Later
            },
        }
    }

    fn open(&mut self, new: &Resource, at: Option<(PlaceAt, &Tab)>) -> Result<(), Off> {
        let (at, keys) = at.map_or_else(
            || {
                let (session, why) = (self.read.session_of(new), why(new.kind));
                (PlaceAt::Detached { session, why }, Vec::new())
            },
            |(at, tab)| (at, vec![*tab.key.as_bytes()]),
        );
        let block = Box::new(self.described(new));
        let op = Op::Open {
            block,
            at,
            on: None,
        };
        self.ask_with(op, Some(new), &keys)
    }

    fn run_again(&mut self, key: ResourceKey, launch: Option<&LaunchSpec>) -> Result<(), Off> {
        let block = block_key(key);
        let row = self.model.block(block);
        let last = row.and_then(|row| row.run.as_ref()).map(|run| run.id);
        let next = self
            .read
            .org
            .resource(&key)
            .and_then(|old| old.activation.as_ref());
        if last >= next.map(|next| run_id(next.id)) {
            return Err(Off::NoRequest);
        }
        self.ask(Op::RunAgain {
            block,
            expected: row.map_or(phux_core::Revision::ZERO, |row| row.revision),
            options_digest: launch.map(digest),
        })
    }

    fn ended(&mut self, key: ResourceKey) -> Result<(), Off> {
        let Some(old) = self.read.org.resource(&key) else {
            // It took its record along. 1.x leaves its children.
            return Err(Off::NotTranslated);
        };
        let run = old.activation.as_ref();
        let Some((run, outcome)) = run.and_then(|run| Some((run.id, outcome(run)?))) else {
            return Ok(());
        };
        self.ask(Op::RunEnded {
            block: block_key(key),
            run: run_id(run),
            outcome,
        })
    }

    fn layout(&self, session: SessionKey) -> Layout {
        self.read.layout(session)
    }

    /// Give a session the layout 1.x has.
    fn arrange(&mut self, session: SessionKey) -> Result<(), Off> {
        if self.model.session(session).is_none() {
            // It shows something from elsewhere now.
            if !self.read.holds(session) {
                return Ok(());
            }
            self.make_empty(session)?;
        }
        let layout = self.layout(session);
        let old = self.tabs(session);
        let kept = |tab: &Tab| layout.tabs.iter().any(|new| new.key == tab.key);
        // 1.x still has it, but nothing in it that the model could show.
        for tab in old.iter().filter(|tab| tab.locked && !kept(tab)) {
            self.lock(tab.key, false)?;
        }
        let seen = self.tabs(session);
        let seen = seen.iter().map(|tab| (tab.key, tab.revision)).collect();
        let tabs = layout.tabs.iter().map(|tab| ArrangedTab {
            key: tab.key,
            name: tab.name.clone(),
            layout: tab.layout.clone(),
        });
        let op = Op::SessionArrange {
            session,
            seen,
            tabs: tabs.collect(),
            remote: layout.remote.into_iter().map(|entry| entry.0).collect(),
        };
        self.ask(op)?;
        for tab in &layout.tabs {
            let is = self.model.tab(tab.key).is_some_and(|is| is.locked);
            if tab.locked && !is {
                self.lock(tab.key, true)?;
            }
        }
        self.settle_lifetime(session)
    }
}

/// SHA-256 of how something is launched, as 1.x stores it.
fn digest(launch: &LaunchSpec) -> [u8; 32] {
    let bytes = serde_json::to_vec(launch).unwrap_or_default();
    Sha256::digest(bytes).into()
}
