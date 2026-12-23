//! A 1.x server: core's own records and rules, with handles beside them.

use std::collections::BTreeMap;

use phux_core::{
    Actor, AuthorityId, CreatePlacement, ExecState, ExitOutcome, ExitPolicy, InstanceId,
    LaunchMode, NewResource, Op, OperationId, Org, Outcome, Reply, Resource, ResourceKey,
    ResourceKind, SequentialKeys, SessionKey, SessionLifetime, Stamp, TerminalLaunch, apply,
};
use phux_protocol::ids as wire;
use phux_protocol::wire::frame::{
    self, ArrangementOwner, ArrangementValue, Command, CommandResult, CommandValue, Committed,
    OrgFilter, OrganizationPage, RecordRevision, ResourceRecord, SessionRecord,
};

use crate::words;

pub const INSTANCE: InstanceId = InstanceId::from_bytes([7; 16]);

/// A close that waits, with the layout as it was.
struct Held {
    session: SessionKey,
    keys: Vec<ResourceKey>,
    before: Vec<phux_core::Group>,
}

pub struct Server {
    pub org: Org,
    keys: SequentialKeys,
    now: u64,
    handles: BTreeMap<ResourceKey, u32>,
    held: Vec<Held>,
    /// Every command that was sent, whoever did.
    pub heard: Vec<Command>,
}

impl Server {
    pub fn new() -> Self {
        let mut org = Org::new(
            AuthorityId::from_bytes([9; 16]),
            SessionKey::from_bytes([8; 16]),
            INSTANCE,
            Stamp(1),
        );
        let mut keys = SequentialKeys::new(*b"compat1 ");
        org.ensure_arrangements(&mut keys);
        Self {
            org,
            keys,
            now: 10,
            handles: BTreeMap::new(),
            held: Vec::new(),
            heard: Vec::new(),
        }
    }

    pub fn run(&mut self, op: Op) -> Result<Reply, phux_core::Refusal> {
        let id = phux_core::FreshKeys::fresh(&mut self.keys);
        self.run_as(OperationId::from_bytes(id), op)
    }

    fn run_as(&mut self, operation: OperationId, op: Op) -> Result<Reply, phux_core::Refusal> {
        self.now += 1;
        let actor = if op.is_report() {
            Actor::system()
        } else {
            Actor::owner()
        };
        let command = phux_core::Command { operation, op };
        let applied = apply(&self.org, &command, &actor, Stamp(self.now), &mut self.keys)?;
        self.org.commit(&applied.transition);
        self.org.ensure_arrangements(&mut self.keys);
        self.start_all();
        Ok(applied.reply)
    }

    /// What was asked to start has started.
    fn start_all(&mut self) {
        let starting = self.org.resources().filter_map(|old| {
            let run = old.activation.as_ref()?;
            (run.state == ExecState::Starting).then_some((old.key, run.id))
        });
        let starting: Vec<_> = starting.collect();
        for (resource, activation) in starting {
            let number = u32::try_from(self.handles.len()).unwrap() + 1;
            self.handles.insert(resource, number);
            let proc = None;
            self.run(Op::ActivationStarted {
                resource,
                activation,
                proc,
            })
            .unwrap();
        }
    }

    pub fn session(&mut self, name: &str) -> SessionKey {
        let reply = self.run(Op::SessionCreate {
            name: name.to_owned(),
            lifetime: SessionLifetime::Persistent,
            attrs: phux_core::Attrs::default(),
            resource: None,
        });
        match reply.unwrap() {
            Reply::Ok { created, .. } => created.session.unwrap(),
            other => panic!("{other:?}"),
        }
    }

    pub fn make(
        &mut self,
        session: SessionKey,
        kind: ResourceKind,
        parent: Option<ResourceKey>,
        placement: Option<CreatePlacement>,
        on_exit: ExitPolicy,
    ) -> ResourceKey {
        let launch = match kind {
            ResourceKind::AgentSession => phux_core::LaunchSpec::Agent(phux_core::AgentLaunch {
                provider: "someone".to_owned(),
                native_id: None,
            }),
            _ => phux_core::LaunchSpec::Terminal(TerminalLaunch::default()),
        };
        let resource = NewResource {
            kind,
            name: None,
            launch: Some(launch),
            on_exit,
            parent,
            launch_mode: LaunchMode::Immediate,
        };
        let reply = self.run(Op::ResourceCreate {
            session: Some(session),
            resource,
            placement,
        });
        match reply.unwrap() {
            Reply::Ok { created, .. } | Reply::Accepted { created } => created.resource.unwrap(),
            other @ Reply::Ensured { .. } => panic!("{other:?}"),
        }
    }

    /// A terminal in a tab of its own.
    pub fn pane(&mut self, session: SessionKey) -> ResourceKey {
        let placement = Some(CreatePlacement::NewGroup);
        let kind = ResourceKind::Terminal;
        self.make(session, kind, None, placement, ExitPolicy::Remove)
    }

    pub fn groups(&self, session: SessionKey) -> &[phux_core::Group] {
        let key = self.org.session(&session).unwrap().arrangement.unwrap();
        &self.org.arrangement(&key).unwrap().groups
    }

    /// Change a layout as another client does, whole.
    pub fn arrange(
        &mut self,
        session: SessionKey,
        change: impl FnOnce(&mut Vec<phux_core::Group>),
    ) {
        let mut groups = self.groups(session).to_vec();
        change(&mut groups);
        let key = self.org.session(&session).unwrap().arrangement.unwrap();
        self.run(Op::ArrangementReplace {
            owner: phux_core::ArrangementOwner::Session(session),
            expected: self.org.arrangement(&key).unwrap().revision,
            groups,
            slot_tabs: true,
        })
        .unwrap();
    }

    pub fn exits(&mut self, resource: ResourceKey, code: i32) {
        let run = self.org.resource(&resource).unwrap().activation.clone();
        self.run(Op::ActivationEnded {
            resource,
            activation: run.unwrap().id,
            state: ExecState::Completed,
            outcome: Outcome::Exit(ExitOutcome {
                status: Some(code),
                signal: None,
            }),
            diagnostic: None,
        })
        .unwrap();
    }

    pub fn handle(&self, key: ResourceKey) -> wire::ResourceId {
        wire::ResourceId::local(self.handles[&key])
    }

    pub fn by_handle(&self, pane: &wire::ResourceId) -> Option<ResourceKey> {
        let mut all = self.handles.iter();
        let found = all.find(|(_, number)| wire::ResourceId::local(**number) == *pane)?;
        self.org.resource(found.0).map(|old| old.key)
    }

    // ----- what it says -----

    fn session_record(old: &phux_core::Session) -> SessionRecord {
        let arrangement = old.arrangement.unwrap();
        SessionRecord::new(
            words::session(old.key),
            old.name.clone(),
            words::revision(old.revision),
        )
        .with_lifetime(match old.lifetime {
            SessionLifetime::Persistent => frame::SessionLifetime::Persistent,
            SessionLifetime::Ephemeral => frame::SessionLifetime::Ephemeral,
        })
        .with_arrangement(wire::ArrangementKey::new(*arrangement.as_bytes()))
        .with_members(u32::try_from(old.members.len()).unwrap())
    }

    fn record(&self, old: &Resource) -> ResourceRecord {
        let runs = old.activation.as_ref();
        let runs = runs.is_some_and(|run| run.state.is_current());
        ResourceRecord::new(
            words::resource(old.key),
            words::session(old.session),
            words::revision(old.revision),
        )
        .with_name(old.name.clone())
        .with_kind(words::kind(old.kind))
        .with_on_exit(match old.on_exit {
            ExitPolicy::Remove => frame::ExitPolicy::Remove,
            ExitPolicy::Retain => frame::ExitPolicy::Retain,
        })
        .with_activation(old.activation.as_ref().map(words::activation))
        .with_live(runs.then(|| self.handle(old.key)))
    }

    pub fn page(&self, filter: OrgFilter) -> OrganizationPage {
        let authority = wire::AuthorityId::new([9; 16]).unwrap();
        let wanted = |session: SessionKey| match filter {
            OrgFilter::Session(only) => words::core_session(only) == session,
            _ => true,
        };
        let sessions = self.org.sessions().filter(|old| wanted(old.key));
        let resources = self.org.resources().filter(|old| wanted(old.session));
        OrganizationPage::new(authority, wire::Revision::new(1), 1)
            .with_inbox(wire::SessionKey::new([8; 16]))
            .with_sessions(sessions.map(Self::session_record).collect())
            .with_resources(resources.map(|old| self.record(old)).collect())
    }

    pub fn arrangement(&self, key: wire::ArrangementKey) -> Option<ArrangementValue> {
        let core_key = phux_core::ArrangementKey::from_bytes(*key.as_bytes());
        let old = self.org.arrangement(&core_key)?;
        let phux_core::ArrangementOwner::Session(owner) = old.owner else {
            return None;
        };
        Some(ArrangementValue::new(
            key,
            ArrangementOwner::Session(words::session(owner)),
            words::revision(old.revision),
            words::document(&old.groups),
        ))
    }

    // ----- what it does -----

    pub fn answer(&mut self, command: &Command) -> CommandResult {
        self.heard.push(command.clone());
        match command {
            Command::GetOrganization { filter, .. } => {
                let page = Box::new(self.page(*filter));
                return CommandResult::OkWith(CommandValue::OrganizationPage(page));
            }
            Command::ArrangementGet { arrangement } => {
                let value = Box::new(self.arrangement(*arrangement).unwrap());
                return CommandResult::OkWith(CommandValue::Arrangement(value));
            }
            Command::CloseTabResources { ids } | Command::KillResources { ids, .. } => {
                return self.kill(ids);
            }
            Command::KillResource { terminal_id, .. } => {
                return self.kill(std::slice::from_ref(terminal_id));
            }
            Command::HoldClose {
                ids, end_session, ..
            } => return self.hold(ids, *end_session),
            Command::ReopenClosed { ids } => return self.reopen(ids),
            _ => {}
        }
        let operation = *command.idempotency_key().unwrap();
        let before: BTreeMap<_, _> = self.revisions();
        let op = self.op(command);
        let core = OperationId::from_bytes(*operation.as_bytes());
        match self.run_as(core, op) {
            Err(why) => CommandResult::Refused(words::refusal(&why)),
            Ok(reply) => {
                let done = self.receipt(operation, reply, &before);
                CommandResult::OkWith(CommandValue::Committed(Box::new(done)))
            }
        }
    }

    fn revisions(&self) -> BTreeMap<[u8; 16], u64> {
        let sessions = self.org.sessions();
        let sessions = sessions.map(|old| (*old.key.as_bytes(), old.revision.get()));
        let resources = self.org.resources();
        let resources = resources.map(|old| (*old.key.as_bytes(), old.revision.get()));
        let layouts = self.org.arrangements();
        let layouts = layouts.map(|old| (*old.key.as_bytes(), old.revision.get()));
        sessions.chain(resources).chain(layouts).collect()
    }

    fn receipt(
        &self,
        operation: wire::OperationId,
        reply: Reply,
        before: &BTreeMap<[u8; 16], u64>,
    ) -> Committed {
        let (revision, created) = match reply {
            Reply::Ok { revision, created } => (revision, created),
            Reply::Accepted { created } => (None, created),
            Reply::Ensured {
                session, revision, ..
            } => {
                let created = phux_core::Created {
                    session: Some(session),
                    resource: None,
                    arrangement: None,
                    entry: None,
                };
                (Some(revision), created)
            }
        };
        let changed = self.revisions().into_iter();
        let changed = changed.filter(|(key, now)| before.get(key) != Some(now));
        let changed = changed.map(|(key, now)| RecordRevision {
            key,
            revision: wire::Revision::new(now),
        });
        let made = created.resource.and_then(|key| self.org.resource(&key));
        let run = made.and_then(|made| made.activation.as_ref());
        let target = made.zip(run).map(|(made, run)| frame::LiveTarget {
            resource: self.handle(made.key),
            instance: wire::ServerInstance::new(*INSTANCE.as_bytes()),
            activation: wire::ActivationId::new(run.id.get()),
        });
        let revision = revision.map_or(wire::Revision::new(0), words::revision);
        Committed::new(operation, revision)
            .with_session(created.session.map(words::session))
            .with_resource(created.resource.map(words::resource))
            .with_target(target)
            .with_revisions(changed.collect())
    }

    /// End panes and drop their records, as a close does.
    fn kill(&mut self, ids: &[wire::ResourceId]) -> CommandResult {
        for pane in ids {
            let Some(resource) = self.by_handle(pane) else {
                continue;
            };
            let run = self.org.resource(&resource).unwrap().activation.clone();
            let run = run.unwrap();
            if run.state.is_current() {
                let ended = self.run(Op::ActivationEnded {
                    resource,
                    activation: run.id,
                    state: ExecState::Completed,
                    outcome: Outcome::Exit(ExitOutcome {
                        status: None,
                        signal: Some(1),
                    }),
                    diagnostic: None,
                });
                ended.unwrap();
            }
            if self.org.resource(&resource).is_some() {
                self.run(Op::ResourceRemove { resource }).unwrap();
            }
        }
        CommandResult::Ok
    }

    fn hold(&mut self, ids: &[wire::ResourceId], end_session: bool) -> CommandResult {
        let keys = ids.iter().filter_map(|pane| self.by_handle(pane));
        let keys: Vec<_> = keys.collect();
        let session = self.org.resource(&keys[0]).unwrap().session;
        let before = self.groups(session).to_vec();
        if !end_session {
            self.arrange(session, |groups| {
                let gone = |entry: &phux_core::EntryRef| {
                    entry.resource().is_some_and(|key| keys.contains(&key))
                };
                groups.retain(|group| !group.tree.leaves().iter().all(|leaf| gone(leaf)));
            });
        }
        self.held.push(Held {
            session,
            keys,
            before,
        });
        CommandResult::Ok
    }

    fn reopen(&mut self, ids: &[wire::ResourceId]) -> CommandResult {
        let named: Vec<_> = ids.iter().filter_map(|pane| self.by_handle(pane)).collect();
        let at = if ids.is_empty() {
            self.held.len().checked_sub(1)
        } else {
            let mut held = self.held.iter();
            held.position(|held| held.keys.iter().any(|key| named.contains(key)))
        };
        let held = self.held.remove(at.unwrap());
        self.arrange(held.session, |groups| *groups = held.before);
        let shown = self.handle(held.keys[0]);
        CommandResult::OkWith(CommandValue::ResourceId(shown))
    }

    /// The time of every close that waits is up.
    pub fn time_is_up(&mut self) {
        for held in std::mem::take(&mut self.held) {
            let panes: Vec<_> = held.keys.iter().map(|key| self.handle(*key)).collect();
            self.kill(&panes);
        }
    }
}
