//! A registry harness that runs commands with deterministic keys and checks
//! every organization invariant after each commit.

#![allow(dead_code, reason = "shared test support")]

use phux_core::{
    Actor, Applied, ArrangementOwner, AuthorityId, Command, EntryRef, EntryTarget, ExitPolicy,
    Group, InstanceId, LaunchSpec, NewResource, Op, OperationId, Org, Refusal, Registry, Resource,
    ResourceKey, ResourceKind, SequentialKeys, Session, SessionKey, SessionLifetime, SourcePin,
    Stamp, TerminalLaunch, TerminateMode,
};

use crate::layout_steps::split_evenly;
use crate::oracle::faults;

pub const INSTANCE: InstanceId = InstanceId::from_bytes([9; 16]);

pub struct Harness {
    pub reg: Registry,
    pub keys: SequentialKeys,
    pub ops: u64,
    pub now: u64,
}

impl Harness {
    pub fn new() -> Self {
        let org = Org::new(
            AuthorityId::from_bytes([1; 16]),
            SessionKey::from_bytes([2; 16]),
            INSTANCE,
            Stamp(1),
        );
        Self {
            reg: Registry::new(org),
            keys: SequentialKeys::new(*b"testkeys"),
            ops: 0,
            now: 1,
        }
    }

    pub const fn inbox(&self) -> SessionKey {
        self.reg.org().authority().inbox_session
    }

    pub fn next_op(&mut self) -> OperationId {
        self.ops += 1;
        let mut bytes = [0xaa; 16];
        bytes[8..].copy_from_slice(&self.ops.to_be_bytes());
        OperationId::from_bytes(bytes)
    }

    /// Run `op` as `actor` with a fresh operation id.
    pub fn run_as(&mut self, actor: &Actor, op: Op) -> Result<Applied, Refusal> {
        let operation = self.next_op();
        self.run_cmd(actor, &Command { operation, op })
    }

    /// Run `cmd` as `actor`; on success commit it and check invariants.
    pub fn run_cmd(&mut self, actor: &Actor, cmd: &Command) -> Result<Applied, Refusal> {
        self.now += 1;
        let before = self.reg.org().clone();
        let result = self
            .reg
            .execute(cmd, actor, Stamp(self.now), &mut self.keys)
            .map(|(applied, _)| applied);
        match &result {
            Ok(_) => {
                if let Err(e) = self.reg.org().check_invariants() {
                    panic!("{e} after {:?}", cmd.op);
                }
            }
            Err(_) => assert_eq!(self.reg.org(), &before, "a refusal changed state"),
        }
        result
    }

    /// Run `op` as the owner under the caller's `operation` id, so a retry
    /// can reuse it.
    pub fn run_op(&mut self, operation: OperationId, op: Op) -> Result<Applied, Refusal> {
        self.run_cmd(&Actor::owner(), &Command { operation, op })
    }

    pub fn run(&mut self, op: Op) -> Result<Applied, Refusal> {
        self.run_as(&Actor::owner(), op)
    }

    pub fn report(&mut self, op: Op) -> Result<Applied, Refusal> {
        self.run_as(&Actor::system(), op)
    }

    pub fn session(&self, key: SessionKey) -> Session {
        self.reg
            .org()
            .session(&key)
            .cloned()
            .expect("session exists")
    }

    pub fn resource(&self, key: ResourceKey) -> Resource {
        self.reg
            .org()
            .resource(&key)
            .cloned()
            .expect("resource exists")
    }

    pub fn create_session(&mut self, name: &str, lifetime: SessionLifetime) -> SessionKey {
        let resource = (lifetime == SessionLifetime::Ephemeral).then(shell);
        let applied = self
            .run(Op::SessionCreate {
                name: name.to_owned(),
                lifetime,
                attrs: phux_core::Attrs::default(),
                resource,
            })
            .expect("session create");
        created(&applied).0.expect("session key")
    }

    pub fn create_resource(&mut self, session: SessionKey, spec: NewResource) -> ResourceKey {
        let applied = self
            .create(Some(session), spec, None)
            .expect("resource create");
        created(&applied).1.expect("resource key")
    }

    pub fn undo(&mut self, original: phux_core::OperationId) -> Result<Applied, Refusal> {
        self.run(Op::OrganizationUndo {
            original,
            expected: vec![],
        })
    }

    pub fn create(
        &mut self,
        session: Option<SessionKey>,
        resource: NewResource,
        placement: Option<phux_core::CreatePlacement>,
    ) -> Result<Applied, Refusal> {
        self.run(Op::ResourceCreate {
            session,
            resource,
            placement,
        })
    }

    /// Move `resource` from `from` to `to`, pinning both sessions at their
    /// current revisions.
    pub fn move_resource(
        &mut self,
        resource: ResourceKey,
        from: SessionKey,
        to: SessionKey,
    ) -> Result<Applied, Refusal> {
        let (from_expected, to_expected) = (self.session(from).revision, self.session(to).revision);
        self.run(Op::ResourceMove {
            resource,
            from,
            from_expected,
            to,
            to_expected,
        })
    }

    /// Write `tabs` as the layout of `s`.
    pub fn show(&mut self, s: SessionKey, tabs: Vec<Group>) {
        let key = self.session(s).arrangement.expect("arranged");
        let expected = self.reg.org().arrangement(&key).expect("kept").revision;
        self.run(Op::ArrangementReplace {
            owner: ArrangementOwner::Session(s),
            expected,
            groups: tabs,
            slot_tabs: true,
        })
        .expect("layout");
    }

    pub fn lock(&mut self, s: SessionKey, tab: u8) {
        self.run(Op::ArrangementLock {
            owner: ArrangementOwner::Session(s),
            group: [tab; 16],
            locked: true,
        })
        .expect("lock");
    }

    /// Run `op` and require that it broke no rule; a refusal breaks none.
    pub fn judge(&mut self, op: &Op) -> Result<(), Refusal> {
        let before = self.reg.org().clone();
        self.run(op.clone())?;
        let broken = faults(&before, self.reg.org(), &op.into());
        assert!(broken.is_empty(), "broke {broken:?}");
        Ok(())
    }

    pub fn moving(&self, resource: ResourceKey, to: SessionKey) -> Op {
        let from = self.resource(resource).session;
        Op::ResourceMoveMany {
            resources: vec![resource],
            sources: vec![SourcePin {
                session: from,
                expected: self.session(from).revision,
            }],
            to,
            to_expected: self.session(to).revision,
        }
    }

    pub fn terminating(&self, resource: ResourceKey) -> Op {
        Op::ResourceTerminate {
            resource,
            activation: self.resource(resource).activation.expect("launched").id,
            mode: TerminateMode::Graceful,
        }
    }

    pub fn shell_in(&mut self, session: SessionKey) -> ResourceKey {
        self.create_resource(session, shell())
    }
}

pub const fn created(applied: &Applied) -> (Option<SessionKey>, Option<ResourceKey>) {
    match applied.reply {
        phux_core::Reply::Ok { created, .. } | phux_core::Reply::Accepted { created } => {
            (created.session, created.resource)
        }
        phux_core::Reply::Ensured { session, .. } => (Some(session), None),
    }
}

/// An interactive shell: removed when it exits.
pub fn shell() -> NewResource {
    NewResource {
        kind: ResourceKind::Terminal,
        name: None,
        launch: Some(LaunchSpec::Terminal(TerminalLaunch::default())),
        on_exit: ExitPolicy::Remove,
        parent: None,
        launch_mode: phux_core::LaunchMode::Immediate,
    }
}

/// A launched command: retained with its outcome.
pub fn job() -> NewResource {
    NewResource {
        on_exit: ExitPolicy::Retain,
        ..shell()
    }
}

/// An entry showing a pane on another host.
pub fn remote(entry: u8) -> EntryRef {
    let host = "box".to_owned();
    EntryRef::new([entry; 16], EntryTarget::Satellite { host, id: 7 })
}

pub const fn local(entry: u8, resource: ResourceKey) -> EntryRef {
    EntryRef::member([entry; 16], resource)
}

pub fn tab(id: u8, slots: Vec<EntryRef>) -> Group {
    Group {
        id: [id; 16],
        name: None,
        tree: split_evenly(slots).expect("a slot"),
        locked: false,
    }
}

/// Persistent sessions `work` and `other`, both empty.
pub fn two_sessions() -> (Harness, SessionKey, SessionKey) {
    let mut h = Harness::new();
    let work = h.create_session("work", SessionLifetime::Persistent);
    let other = h.create_session("other", SessionLifetime::Persistent);
    (h, work, other)
}
