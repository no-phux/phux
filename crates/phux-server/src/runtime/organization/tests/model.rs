//! A client of the server's own command handlers, held to core's rules
//! (`phux-core/tests/domain/oracle.rs`). It adds what core cannot see: the
//! older kill commands, Undo Close, and clients that read a layout and write
//! it back. [`random`] drives it at random; [`faults`](super::faults) by hand.

use std::time::Duration;

use phux_core::ids::ResourceId as CoreId;
use phux_core::{
    ArrangementOwner, EntryRef, EntryTarget, Group, LayoutNode, ResourceKey, SessionKey, SplitDir,
};
use phux_protocol::ids::{ResourceId, ResourceKind};
use phux_protocol::wire::frame::{
    ArrangementValue, CreatePlacement, ExitPolicy, LaunchMode, MoveItem, SplitDirection,
};

use super::*;
use crate::runtime::apps::terminal::test_support::detached_terminal;
use crate::runtime::undo_close::{handle_hold, handle_reopen};

#[path = "../../../../../phux-core/tests/domain/oracle.rs"]
pub(super) mod oracle;
mod random;
use oracle::{Fault, Intent, entries, groups};

const GRACE_MS: u32 = 1_000;

fn pick<T: Copy>(items: &[T], i: usize) -> Option<T> {
    items.get(i.checked_rem(items.len())?).copied()
}

/// A server with sessions `one` and `two`, each with a running terminal, and
/// the client that drives it.
pub(super) struct Model {
    pub(super) state: SharedState,
    root: CancellationToken,
    /// Operation ids and layout entry ids, in one sequence.
    next: u32,
    moves: Vec<OperationId>,
    /// Sessions whose own close is waiting out its grace.
    closing: Vec<SessionKey>,
}

impl Model {
    pub(super) fn new() -> Self {
        let model = Self {
            state: SharedState::new(),
            root: CancellationToken::new(),
            next: 0,
            moves: Vec::new(),
            closing: Vec::new(),
        };
        for name in ["one", "two"] {
            let (_, pane) = model.state.with_mut(|s| s.seed_session(name));
            model.run(pane);
        }
        model
    }

    /// Give `pane` an engine, so it has a wire id and a live activation.
    fn run(&self, pane: CoreId) {
        self.state.with_mut(|s| {
            let handle = detached_terminal();
            let _ = s.register_resource_handle(pane, handle, CancellationToken::new());
            if let Some(token) = s.activation_token(pane) {
                s.activation_started(token, None);
            }
        });
    }

    fn id(&mut self) -> [u8; 16] {
        self.next += 1;
        let mut id = [0xee; 16];
        id[12..].copy_from_slice(&self.next.to_be_bytes());
        id
    }

    fn operation(&mut self) -> Option<OperationId> {
        OperationId::new(self.id())
    }

    fn org(&self) -> phux_core::Org {
        self.state.with(|s| s.org().clone())
    }

    fn sessions(&self) -> Vec<SessionKey> {
        self.org().sessions().map(|s| s.key).collect()
    }

    fn resources(&self) -> Vec<ResourceKey> {
        self.org().resources().map(|r| r.key).collect()
    }

    pub(super) fn members(&self, name: &str) -> Vec<ResourceKey> {
        self.org()
            .session_by_name(name)
            .map_or_default(|s| s.members.clone())
    }

    pub(super) fn session(&self, name: &str) -> Option<SessionKey> {
        self.org().session_by_name(name).map(|s| s.key)
    }

    pub(super) fn layout(&self, s: SessionKey) -> Vec<Group> {
        let org = self.org();
        groups(&org, org.session(&s)).to_vec()
    }

    pub(super) fn wire(&self, r: ResourceKey) -> Option<ResourceId> {
        self.state.with(|s| {
            let id = s.registry().resource_id(&r)?;
            s.idspace.resource_wire(id).cloned()
        })
    }

    fn picked(&self, rs: &[usize]) -> Vec<ResourceKey> {
        let all = self.resources();
        let mut picked: Vec<_> = rs.iter().filter_map(|i| pick(&all, *i)).collect();
        picked.sort();
        picked.dedup();
        picked
    }

    fn wires(&self, keys: &[ResourceKey]) -> Vec<ResourceId> {
        keys.iter().filter_map(|key| self.wire(*key)).collect()
    }

    pub(super) fn send(&self, command: Command) -> CommandResult {
        handle(&self.state, CLIENT, command, &self.root)
    }

    pub(super) fn terminal(&self, s: SessionKey) -> Option<ResourceKey> {
        let pane = self.state.with_mut(|state| {
            let id = state.registry().session_id(&s)?;
            state.add_pane_to_session(id)
        })?;
        self.run(pane);
        self.state.with(|s| s.registry().resource_key(pane))
    }

    fn read(&self, s: SessionKey) -> Option<ArrangementValue> {
        let key = self.org().session(&s)?.arrangement?;
        let arrangement = ow::arrangement_key(key)?;
        match self.send(Command::ArrangementGet { arrangement }) {
            CommandResult::OkWith(CommandValue::Arrangement(value)) => Some(*value),
            _ => None,
        }
    }

    fn write(
        &mut self,
        read: &ArrangementValue,
        document: ArrangementDoc,
        slot_tabs: bool,
    ) -> Option<CommandResult> {
        let operation = self.operation()?;
        Some(self.send(Command::ArrangementReplace {
            operation,
            arrangement: read.key,
            expected: read.revision,
            document,
            slot_tabs,
        }))
    }

    /// Show `tabs` in `s`: each inner list is one slot, first pane in front.
    pub(super) fn show(
        &mut self,
        s: SessionKey,
        tabs: &[Vec<Vec<ResourceKey>>],
        remote: bool,
    ) -> Option<CommandResult> {
        let mut written = Vec::new();
        for (at, slots) in (1_u8..).zip(tabs) {
            let mut leaves = Vec::new();
            for slot in slots {
                let strip = slot.iter().map(|r| EntryRef::member(self.id(), *r));
                leaves.extend(EntryRef::from_strip(strip.collect(), 0));
            }
            if remote && at == 1 {
                let host = "box".to_owned();
                leaves.push(EntryRef::new(
                    self.id(),
                    EntryTarget::Satellite { host, id: 7 },
                ));
            }
            let tree = leaves
                .into_iter()
                .map(LayoutNode::Leaf)
                .reduce(|a, b| LayoutNode::Split {
                    dir: SplitDir::Vertical,
                    ratio: 0.5,
                    left: Box::new(a),
                    right: Box::new(b),
                });
            written.extend(tree.map(|tree| Group {
                id: [at; 16],
                name: None,
                tree,
                locked: false,
            }));
        }
        let read = self.read(s)?;
        self.write(&read, ow::document(&written), true)
    }

    pub(super) fn lock(&mut self, s: SessionKey, group: [u8; 16], locked: bool) -> Option<()> {
        let arrangement = ow::arrangement_key(self.org().session(&s)?.arrangement?)?;
        let operation = self.operation()?;
        self.send(Command::ArrangementLock {
            operation,
            arrangement,
            group,
            locked,
        });
        Some(())
    }

    pub(super) fn move_to(&mut self, rs: &[ResourceKey], to: SessionKey) -> Option<CommandResult> {
        let org = self.org();
        let revision = |s: &SessionKey| org.session(s).map(|s| ow::revision(s.revision));
        let items = rs
            .iter()
            .map(|r| {
                let from = org.resource(r)?.session;
                Some(MoveItem {
                    resource: ow::resource_key(*r)?,
                    from: ow::session_key(from)?,
                    from_expected: revision(&from)?,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let operation = self.operation()?;
        let result = self.send(Command::ResourceMoveMany {
            operation,
            items,
            to: ow::session_key(to)?,
            to_expected: revision(&to)?,
        });
        self.moves.push(operation);
        Some(result)
    }

    pub(super) fn terminate(&mut self, r: ResourceKey) -> Option<CommandResult> {
        let row = page(&self.state, OrgFilter::Resource(ow::resource_key(r)?))
            .resources
            .pop()?;
        let (live, activation) = (row.live?, row.activation?);
        let operation = self.operation()?;
        Some(self.send(Command::ResourceTerminate {
            operation,
            target: LiveTarget {
                resource: live,
                instance: activation.instance,
                activation: activation.id,
            },
            mode: TerminateMode::Graceful,
        }))
    }

    /// The process of `r` is gone; the server reaps it.
    pub(super) fn exit(&self, r: ResourceKey) {
        self.state.with_mut(|s| {
            if let Some(id) = s.registry().resource_id(&r) {
                s.reap_resource(id);
            }
        });
    }

    pub(super) async fn kill(&self, rs: &[ResourceKey]) -> CommandResult {
        let ids = self.wires(rs);
        crate::runtime::commands::handle_kill_terminals(&self.state, CLIENT, &ids, None).await
    }

    pub(super) fn hold(&self, rs: &[ResourceKey], end_session: bool) -> CommandResult {
        handle_hold(
            &self.state,
            CLIENT,
            &self.wires(rs),
            GRACE_MS,
            end_session,
            &self.root,
        )
    }

    pub(super) fn reopen(&self, r: Option<ResourceKey>) -> CommandResult {
        let ids: Vec<_> = r.and_then(|r| self.wire(r)).into_iter().collect();
        handle_reopen(&self.state, &ids)
    }

    /// Let every held close run out. Time is paused, so this waits for none.
    pub(super) async fn expire(&self) {
        tokio::time::sleep(Duration::from_millis(u64::from(GRACE_MS) * 2)).await;
    }

    pub(super) fn child(&self, parent: ResourceKey) -> Option<()> {
        let agent = phux_core::resource::AgentFacet {
            provider: "test".to_owned(),
            native_id: None,
            state: None,
        };
        self.state.with_mut(|s| {
            let parent = s.registry().resource_id(&parent)?;
            s.new_agent_session(parent, &agent).map(drop)
        })
    }

    /// A deferred terminal: placed by the create, started by nobody.
    fn placed(&mut self, s: SessionKey, beside: Option<usize>) -> Option<CommandResult> {
        let placement = match beside {
            None => CreatePlacement::NewGroup,
            Some(at) => {
                let layout = self.layout(s);
                let shown: Vec<_> = (layout.iter().flat_map(entries))
                    .filter_map(|e| Some((e.entry, e.resource()?)))
                    .collect();
                let (entry, resource) = pick(&shown, at)?;
                let resource = ow::resource_key(resource)?;
                let row = page(&self.state, OrgFilter::Resource(resource))
                    .resources
                    .pop()?;
                let activation = row.activation?;
                CreatePlacement::Beside {
                    entry,
                    resource,
                    instance: activation.instance,
                    activation: activation.id,
                    dir: SplitDirection::Vertical,
                    ratio: 0.5,
                }
            }
        };
        let operation = self.operation()?;
        Some(self.send(Command::ResourceCreate {
            operation,
            session: ow::session_key(s)?,
            kind: ResourceKind::Terminal,
            launch: Some(Box::new(LaunchSpec::new(Vec::new()))),
            name: None,
            on_exit: ExitPolicy::Remove,
            launch_mode: LaunchMode::Deferred,
            placement: Some(Box::new(placement)),
            retain_secs: None,
        }))
    }

    /// The rules broken between `before` and now.
    pub(super) fn broken(&self, before: &phux_core::Org, intent: &Intent) -> Vec<Fault> {
        let after = self.org();
        assert_eq!(after.check_invariants(), Ok(()));
        for arrangement in after.arrangements() {
            assert!(matches!(arrangement.owner, ArrangementOwner::Session(_)));
        }
        oracle::faults(before, &after, intent)
    }

    pub(super) fn now(&self) -> phux_core::Org {
        self.org()
    }
}
