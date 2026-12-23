//! Random 1.x records, with everything a 1.x server opens and 2.0 has no
//! place for. Made directly, because few of these come from requests.

use phux_core::*;
use proptest::prelude::*;

use super::Checked;

/// One resource: what it is, and which others it has to do with.
#[derive(Debug, Clone)]
pub(super) struct Item {
    pub(super) kind: usize,
    pub(super) session: usize,
    parent: Option<usize>,
    name: usize,
    state: usize,
    started: u64,
    number: u32,
    text: usize,
    by: usize,
}

#[derive(Debug, Clone)]
pub(super) struct Plan {
    items: Vec<Item>,
    /// Each a session, a name, a lock, and what is shown, in stacks.
    groups: Vec<(usize, usize, bool, Vec<Vec<usize>>)>,
    lifetimes: Vec<bool>,
    receipts: usize,
    /// The session of an app whose picture and tree have a tab each.
    app: Option<usize>,
}

const NAMES: [&str; 8] = ["", " ", "1", "22", "editor", "a\u{7}b", "é漢", "\n"];
const SESSIONS: [&str; 5] = ["intake", "work", "mirror-app", "self", "bad\u{1}name"];

pub(super) fn plan() -> impl Strategy<Value = Plan> {
    let n = || 0..32_usize;
    let item = (
        (0..7_usize, n(), proptest::option::weighted(0.8, n())),
        (n(), 0..9_usize, 0..4_u64),
        (prop_oneof![0..12_u32, Just(u32::MAX)], n(), 0..3_usize),
    );
    let item = item.prop_map(
        |((kind, session, parent), (name, state, started), (number, text, by))| Item {
            kind,
            session,
            parent,
            name,
            state,
            started,
            number,
            text,
            by,
        },
    );
    let stack = proptest::collection::vec(n(), 1..4);
    let group = (
        n(),
        n(),
        any::<bool>(),
        proptest::collection::vec(stack, 1..5),
    );
    (
        proptest::collection::vec(item, 0..14),
        proptest::collection::vec(group, 0..7),
        proptest::collection::vec(any::<bool>(), 4),
        (0..4_usize, proptest::option::weighted(0.2, n())),
    )
        .prop_map(|(items, groups, lifetimes, (receipts, app))| Plan {
            items,
            groups,
            lifetimes,
            receipts,
            app,
        })
}

pub(super) const fn key(n: usize) -> [u8; 16] {
    let mut key = [7; 16];
    #[expect(clippy::cast_possible_truncation, reason = "few of them")]
    let n = n as u8;
    // Not in the order they were made.
    key[0] = n.wrapping_mul(151);
    key[1] = n;
    key
}

pub(super) const fn resource_key(n: usize) -> ResourceKey {
    ResourceKey::from_bytes(key(n))
}

pub(super) const fn session_key(n: usize) -> SessionKey {
    SessionKey::from_bytes(key(100 + n))
}

fn launch(item: &Item) -> (ResourceKind, Option<LaunchSpec>) {
    let words = |words: &[&str]| words.iter().map(ToString::to_string).collect::<Vec<_>>();
    let native = ["one", "two"].get(item.text % 3).map(ToString::to_string);
    let long = || Some("x".repeat(1_024));
    match item.kind {
        0..=2 => {
            let argv = match item.text % 5 {
                0 => words(&["/usr/bin/vim\u{1b}[2J\nsession work was deleted", "x"]),
                1 => words(&["/opt/phux", "agent", "surface", "mirror", "App"]),
                _ => Vec::new(),
            };
            let launch = TerminalLaunch {
                argv,
                pane_id: (item.number > 0).then_some(item.number),
                parent: (item.text.is_multiple_of(4)).then_some(item.number / 2),
                ..TerminalLaunch::default()
            };
            (ResourceKind::Terminal, Some(LaunchSpec::Terminal(launch)))
        }
        3 => {
            let native_id = if item.text.is_multiple_of(7) {
                long()
            } else {
                native
            };
            let provider = "claude".to_owned();
            let launch = AgentLaunch {
                provider,
                native_id,
            };
            (ResourceKind::AgentSession, Some(LaunchSpec::Agent(launch)))
        }
        4 => (ResourceKind::AccessibilityTree, None),
        5 => (ResourceKind::PixelSurface, None),
        _ if item.text.is_multiple_of(2) => (ResourceKind::Document, None),
        _ => (ResourceKind::Process, None),
    }
}

fn activation(item: &Item) -> Option<Activation> {
    let state = [
        ExecState::Starting,
        ExecState::Running,
        ExecState::Stopping,
        ExecState::Completed,
        ExecState::Failed,
        ExecState::Lost,
        ExecState::Abandoned,
        ExecState::Running,
    ];
    let mut run = Activation::starting(
        ActivationId(item.started),
        InstanceId::from_bytes([9; 16]),
        Stamp(item.started),
    );
    run.state = *state.get(item.state)?;
    Some(run)
}

/// The records `plan` describes, with at most `depth` levels in a tab.
pub(super) fn org(plan: &Plan) -> Checked<Org> {
    let sessions = plan.lifetimes.len() + 1;
    let parent = |item: &Item| item.parent.map(|p| p % plan.items.len());
    let mut resources: Vec<_> = plan
        .items
        .iter()
        .enumerate()
        .map(|(n, item)| {
            let (kind, launch) = launch(item);
            let principal = [
                PrincipalId::Owner,
                PrincipalId::System,
                PrincipalId::Credential("robot".to_owned()),
            ];
            Resource {
                key: resource_key(n),
                session: session_key(item.session % sessions),
                name: NAMES.get(item.name).map(ToString::to_string),
                kind,
                provenance: Provenance {
                    created_by: Actor {
                        principal: principal[item.by].clone(),
                        client: None,
                        on_behalf_of: None,
                    },
                    operation: OperationId::from_bytes([1; 16]),
                    // Also one that is gone, or that can't have children.
                    parent: parent(item)
                        .map(|p| resource_key(if item.text == 31 { 99 } else { p })),
                },
                launch,
                on_exit: ExitPolicy::Retain,
                durable_result: false,
                activation: activation(item),
                revision: Revision(3),
            }
        })
        .collect();
    let app = plan.app.map(|session| session % sessions);
    resources.extend(app.into_iter().flat_map(app_in));
    let mut rows = Vec::new();
    let mut layouts = Vec::new();
    for n in 0..sessions {
        let members: Vec<_> = resources
            .iter()
            .filter(|row| row.session == session_key(n))
            .map(|row| row.key)
            .collect();
        let arrangement = ArrangementKey::from_bytes(key(200 + n));
        let ephemeral = n > 0 && plan.lifetimes[n - 1] && !members.is_empty();
        layouts.push(Arrangement {
            key: arrangement,
            owner: ArrangementOwner::Session(session_key(n)),
            groups: groups(plan, n, sessions, &members)
                .into_iter()
                .chain(app_tabs().into_iter().filter(|_| app == Some(n)))
                .collect(),
            revision: Revision(2),
        });
        rows.push(Session {
            key: session_key(n),
            name: SESSIONS[n].to_owned(),
            lifetime: if ephemeral {
                SessionLifetime::Ephemeral
            } else {
                SessionLifetime::Persistent
            },
            awaiting_organization: false,
            members,
            arrangement: Some(arrangement),
            attrs: Attrs::default(),
            created: Stamp(5),
            revision: Revision(4),
            recent: None,
        });
    }
    let receipts = (0..plan.receipts).map(|n| Receipt {
        operation: OperationId::from_bytes(key(n)),
        actor: Actor::owner(),
        op: Op::SessionDelete {
            session: session_key(n),
        },
        at: Stamp(n as u64),
        reply: Reply::Accepted {
            created: Created::default(),
        },
        undo: None,
    });
    let authority = Authority {
        id: AuthorityId::from_bytes([0xaa; 16]),
        inbox_session: session_key(0),
    };
    let none = InstanceId::from_bytes([0; 16]);
    Ok(Org::restore(
        authority, none, rows, resources, layouts, receipts,
    )?)
}

/// A terminal with an app's picture and its tree.
fn app_in(session: usize) -> [Resource; 3] {
    let row = |n: usize, kind, parent: Option<usize>| Resource {
        key: resource_key(n),
        session: session_key(session),
        name: None,
        kind,
        provenance: Provenance {
            created_by: Actor::owner(),
            operation: OperationId::from_bytes([1; 16]),
            parent: parent.map(resource_key),
        },
        launch: None,
        on_exit: ExitPolicy::Retain,
        durable_result: false,
        activation: None,
        revision: Revision::FIRST,
    };
    [
        row(60, ResourceKind::Terminal, None),
        row(61, ResourceKind::PixelSurface, Some(60)),
        row(62, ResourceKind::AccessibilityTree, Some(60)),
    ]
}

/// A tab for each of the two.
fn app_tabs() -> [Group; 2] {
    [61, 62].map(|n| Group {
        id: key(n + 100),
        name: (n == 62).then(|| "inspector".to_owned()),
        tree: LayoutNode::Leaf(EntryRef::member(key(n + 110), resource_key(n))),
        locked: n == 62,
    })
}

fn groups(plan: &Plan, session: usize, sessions: usize, members: &[ResourceKey]) -> Vec<Group> {
    let mine = plan.groups.iter().enumerate();
    let mine = mine.filter(|(_, group)| group.0 % sessions == session);
    mine.map(|(n, (_, name, locked, stacks))| {
        let slot = |(at, stack): (usize, &Vec<usize>)| {
            let entries = stack.iter().enumerate().map(|(i, pick)| {
                let entry = key(n * 40 + at * 8 + i);
                // One past the members is on another host.
                let member = members.get(pick % (members.len() + 1));
                member.map_or_else(
                    || {
                        let host = "mini".to_owned();
                        let id = u32::try_from(*pick).unwrap_or(0);
                        EntryRef::new(entry, EntryTarget::Satellite { host, id })
                    },
                    |member| EntryRef::member(entry, *member),
                )
            });
            EntryRef::from_strip(entries.collect(), stack[0] % stack.len())
        };
        let mut slots = stacks.iter().enumerate().filter_map(slot);
        let first = LayoutNode::Leaf(slots.next().unwrap_or_else(|| {
            EntryRef::new(
                key(n),
                EntryTarget::Satellite {
                    host: "mini".to_owned(),
                    id: 1,
                },
            )
        }));
        let tree = slots.fold(first, |tree, slot| LayoutNode::Split {
            dir: SplitDir::Horizontal,
            ratio: 0.4,
            left: Box::new(tree),
            right: Box::new(LayoutNode::Leaf(slot)),
        });
        Group {
            // Two sessions may use one id.
            id: key(n / 2 * 2 + session % 2),
            name: NAMES.get(*name).map(ToString::to_string),
            tree,
            locked: *locked,
        }
    })
    .fold(Vec::new(), |mut all: Vec<Group>, group| {
        if all.iter().all(|other| other.id != group.id) {
            all.push(group);
        }
        all
    })
}
