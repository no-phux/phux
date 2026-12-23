//! A few records at a time, made plain and then changed.

use phux_core::*;

use super::org::{resource_key as key, session_key};
use super::*;

/// A few records, each made plain and then changed.
pub(super) struct World {
    pub(super) resources: Vec<Resource>,
    pub(super) groups: Vec<(usize, Group)>,
    pub(super) names: [&'static str; 3],
    pub(super) ephemeral: bool,
}

impl World {
    pub(super) const fn new() -> Self {
        Self {
            resources: Vec::new(),
            groups: Vec::new(),
            names: ["intake", "work", "mirror-app"],
            ephemeral: false,
        }
    }

    pub(super) fn add(
        &mut self,
        kind: ResourceKind,
        session: usize,
        parent: Option<usize>,
    ) -> &mut Resource {
        let n = self.resources.len();
        self.resources.push(Resource {
            key: key(n),
            session: session_key(session),
            name: None,
            kind,
            provenance: Provenance {
                created_by: Actor::owner(),
                operation: OperationId::from_bytes([1; 16]),
                parent: parent.map(key),
            },
            launch: None,
            on_exit: ExitPolicy::Retain,
            durable_result: false,
            activation: None,
            revision: Revision::FIRST,
        });
        &mut self.resources[n]
    }

    pub(super) fn tab(&mut self, session: usize, shows: &[usize]) {
        let n = self.groups.len();
        let leaf = |at: usize| {
            let id = super::org::key(n * 90 + at);
            LayoutNode::Leaf(EntryRef::member(id, key(shows[at])))
        };
        let tree = (1..shows.len()).fold(leaf(0), |tree, at| LayoutNode::Split {
            dir: SplitDir::Vertical,
            ratio: 0.5,
            left: Box::new(leaf(at)),
            right: Box::new(tree),
        });
        let group = Group {
            id: super::org::key(n),
            name: None,
            tree,
            locked: false,
        };
        self.groups.push((session, group));
    }

    pub(super) fn org(&self) -> Checked<Org> {
        let arrangement = |n| ArrangementKey::from_bytes(super::org::key(200 + n));
        let sessions = (0..3).map(|n| Session {
            key: session_key(n),
            name: self.names[n].to_owned(),
            lifetime: if n == 2 && self.ephemeral {
                SessionLifetime::Ephemeral
            } else {
                SessionLifetime::Persistent
            },
            awaiting_organization: false,
            members: self
                .resources
                .iter()
                .filter(|row| row.session == session_key(n))
                .map(|row| row.key)
                .collect(),
            arrangement: Some(arrangement(n)),
            attrs: Attrs::default(),
            created: Stamp(1),
            revision: Revision::FIRST,
            recent: None,
        });
        let layouts = (0..3).map(|n| Arrangement {
            key: arrangement(n),
            owner: ArrangementOwner::Session(session_key(n)),
            groups: self
                .groups
                .iter()
                .filter(|(session, _)| *session == n)
                .map(|(_, group)| group.clone())
                .collect(),
            revision: Revision::FIRST,
        });
        let authority = Authority {
            id: AuthorityId::from_bytes([3; 16]),
            inbox_session: session_key(0),
        };
        let none = InstanceId::from_bytes([0; 16]);
        let resources = self.resources.clone();
        Ok(Org::restore(
            authority,
            none,
            sessions,
            resources,
            layouts,
            [],
        )?)
    }

    pub(super) fn convert(&self) -> Checked<Converted> {
        Ok(convert(&of(&self.org()?), &standing())?)
    }
}

pub(super) const fn ran(started: u64, state: ExecState) -> Activation {
    let mut run = Activation::starting(
        ActivationId::FIRST,
        InstanceId::from_bytes([9; 16]),
        Stamp(started),
    );
    run.state = state;
    run
}

pub(super) const fn running(started: u64) -> Activation {
    ran(started, ExecState::Running)
}

pub(super) const fn over(started: u64) -> Activation {
    ran(started, ExecState::Completed)
}

pub(super) fn terminal(argv: &[&str], number: Option<u32>) -> LaunchSpec {
    LaunchSpec::Terminal(TerminalLaunch {
        argv: argv.iter().map(ToString::to_string).collect(),
        pane_id: number,
        ..TerminalLaunch::default()
    })
}

pub(super) fn is(block: &BlockAt, n: usize) -> bool {
    block.key.0 == block_key(key(n))
}

pub(super) fn agent(native_id: &str) -> LaunchSpec {
    LaunchSpec::Agent(AgentLaunch {
        provider: "claude".to_owned(),
        native_id: Some(native_id.to_owned()),
    })
}
