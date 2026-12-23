//! 1.x commands as core has them.

use std::collections::BTreeMap;

use phux_core::{
    ActivationId, CreatePlacement, ExitPolicy, InstanceId, NewResource, Op, OperationId,
    ResourceKey, SessionKey, SessionLifetime, SourcePin, TerminalLaunch, TerminateMode,
};
use phux_protocol::ids as wire;
use phux_protocol::wire::frame::{self, Command, MoveItem, RecordRevision};

use crate::server::Server;
use crate::words;

impl Server {
    pub fn op(&self, command: &Command) -> Op {
        if let Some(op) = session_op(command) {
            return op;
        }
        let owner_of = |key: &wire::ArrangementKey| {
            let key = phux_core::ArrangementKey::from_bytes(*key.as_bytes());
            self.org.arrangement(&key).unwrap().owner
        };
        match command {
            Command::ArrangementLock {
                arrangement,
                group,
                locked,
                ..
            } => Op::ArrangementLock {
                owner: owner_of(arrangement),
                group: *group,
                locked: *locked,
            },
            Command::ArrangementReplace {
                arrangement,
                expected,
                document,
                slot_tabs,
                ..
            } => Op::ArrangementReplace {
                owner: owner_of(arrangement),
                expected: words::core_revision(*expected),
                groups: words::groups(document),
                slot_tabs: *slot_tabs,
            },
            Command::ResourceCreate {
                session,
                launch: first,
                name,
                on_exit,
                placement,
                ..
            } => Op::ResourceCreate {
                session: Some(words::core_session(*session)),
                resource: NewResource {
                    name: name.clone(),
                    on_exit: match on_exit {
                        frame::ExitPolicy::Retain => ExitPolicy::Retain,
                        _ => ExitPolicy::Remove,
                    },
                    ..launch(first.as_ref().unwrap())
                },
                placement: placement.as_deref().map(place),
            },
            Command::ResourceMoveMany {
                items,
                to,
                to_expected,
                ..
            } => moves(items, *to, *to_expected),
            Command::ResourceRename { resource, name, .. } => Op::ResourceRename {
                resource: words::core_resource(*resource),
                name: name.clone(),
            },
            Command::ResourceRemove { resource, .. } => Op::ResourceRemove {
                resource: words::core_resource(*resource),
            },
            Command::ResourceTerminate { target, .. } => Op::ResourceTerminate {
                resource: self.by_handle(&target.resource).unwrap(),
                activation: ActivationId(target.activation.get()),
                mode: TerminateMode::Graceful,
            },
            Command::ResourceRelaunch {
                resource, expected, ..
            } => Op::ResourceRelaunch {
                resource: words::core_resource(*resource),
                expected: words::core_revision(*expected),
                launch: None,
            },
            Command::OrganizationUndo { undo, expected, .. } => Op::OrganizationUndo {
                original: OperationId::from_bytes(*undo.as_bytes()),
                expected: expected.iter().filter_map(|pin| self.pin(pin)).collect(),
            },
            other => panic!("not a command this test knows: {other:?}"),
        }
    }

    fn pin(&self, pin: &RecordRevision) -> Option<phux_core::RevisionPin> {
        use phux_core::RecordRef;
        let all = [
            RecordRef::Session(SessionKey::from_bytes(pin.key)),
            RecordRef::Resource(ResourceKey::from_bytes(pin.key)),
            RecordRef::Arrangement(phux_core::ArrangementKey::from_bytes(pin.key)),
        ];
        let mut all = all.into_iter();
        let record = all.find(|record| self.org.revision_of(*record).is_some())?;
        let revision = words::core_revision(pin.revision);
        Some(phux_core::RevisionPin { record, revision })
    }
}

fn session_op(command: &Command) -> Option<Op> {
    let lifetime = |old: frame::SessionLifetime| match old {
        frame::SessionLifetime::Ephemeral => SessionLifetime::Ephemeral,
        _ => SessionLifetime::Persistent,
    };
    Some(match command {
        Command::SessionCreate {
            name,
            lifetime: old,
            launch: first,
            ..
        } => Op::SessionCreate {
            name: name.clone(),
            lifetime: lifetime(*old),
            attrs: phux_core::Attrs::default(),
            resource: first.as_deref().map(launch),
        },
        Command::SessionEnsure {
            name,
            lifetime: old,
            launch: first,
            ..
        } => Op::SessionEnsure {
            name: name.clone(),
            lifetime: lifetime(*old),
            attrs: phux_core::Attrs::default(),
            resource: first.as_deref().map(launch),
        },
        Command::SessionRename { session, name, .. } => Op::SessionRename {
            session: words::core_session(*session),
            name: name.clone(),
        },
        Command::SessionKill { session, .. } => Op::SessionKill {
            session: words::core_session(*session),
        },
        Command::SessionDelete { session, .. } => Op::SessionDelete {
            session: words::core_session(*session),
        },
        _ => return None,
    })
}

fn launch(old: &frame::LaunchSpec) -> NewResource {
    let launch = TerminalLaunch {
        argv: old.command.clone(),
        ..TerminalLaunch::default()
    };
    NewResource::child(phux_core::LaunchSpec::Terminal(launch), None)
}

const fn place(place: &frame::CreatePlacement) -> CreatePlacement {
    match place {
        frame::CreatePlacement::NewGroup => CreatePlacement::NewGroup,
        frame::CreatePlacement::Beside {
            entry,
            resource,
            instance,
            activation,
            dir,
            ratio,
        } => CreatePlacement::Beside {
            entry: *entry,
            resource: words::core_resource(*resource),
            instance: InstanceId::from_bytes(*instance.as_bytes()),
            activation: ActivationId(activation.get()),
            dir: words::core_dir(*dir),
            ratio: *ratio,
        },
    }
}

fn moves(items: &[MoveItem], to: wire::SessionKey, to_expected: wire::Revision) -> Op {
    let mut sources = BTreeMap::new();
    for item in items {
        let expected = words::core_revision(item.from_expected);
        sources.insert(words::core_session(item.from), expected);
    }
    let pin = |(session, expected)| SourcePin { session, expected };
    Op::ResourceMoveMany {
        resources: items
            .iter()
            .map(|item| words::core_resource(item.resource))
            .collect(),
        sources: sources.into_iter().map(pin).collect(),
        to: words::core_session(to),
        to_expected: words::core_revision(to_expected),
    }
}
