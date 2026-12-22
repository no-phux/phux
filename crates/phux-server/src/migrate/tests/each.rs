//! Each rule of the conversion by itself.

use phux_core::block::{Evidence, Facts, Home, LayoutNode as Layout, MAX_LAYOUT_DEPTH, RunState};
use phux_core::*;

use super::org::{resource_key as key, session_key};
use super::*;

/// A few records, each made plain and then changed.
struct World {
    resources: Vec<Resource>,
    groups: Vec<(usize, Group)>,
    names: [&'static str; 3],
    ephemeral: bool,
}

impl World {
    const fn new() -> Self {
        Self {
            resources: Vec::new(),
            groups: Vec::new(),
            names: ["intake", "work", "mirror-app"],
            ephemeral: false,
        }
    }

    fn add(&mut self, kind: ResourceKind, session: usize, parent: Option<usize>) -> &mut Resource {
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

    fn tab(&mut self, session: usize, shows: &[usize]) {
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

    fn org(&self) -> Checked<Org> {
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

    fn convert(&self) -> Checked<Converted> {
        Ok(convert(&of(&self.org()?), &standing())?)
    }
}

const fn ran(started: u64, state: ExecState) -> Activation {
    let mut run = Activation::starting(
        ActivationId::FIRST,
        InstanceId::from_bytes([9; 16]),
        Stamp(started),
    );
    run.state = state;
    run
}

const fn running(started: u64) -> Activation {
    ran(started, ExecState::Running)
}

const fn over(started: u64) -> Activation {
    ran(started, ExecState::Completed)
}

fn terminal(argv: &[&str], number: Option<u32>) -> LaunchSpec {
    LaunchSpec::Terminal(TerminalLaunch {
        argv: argv.iter().map(ToString::to_string).collect(),
        pane_id: number,
        ..TerminalLaunch::default()
    })
}

fn agent(native_id: &str) -> LaunchSpec {
    LaunchSpec::Agent(AgentLaunch {
        provider: "claude".to_owned(),
        native_id: Some(native_id.to_owned()),
    })
}

#[test]
fn a_block_is_the_conversation_its_agent_will_name() -> Checked {
    let long = "n".repeat(1_024);
    // Over, over and later, running, running since longer: and by key.
    for (runs, first) in [
        ([Some(over(9)), Some(running(1)), Some(running(2))], 3),
        ([Some(over(9)), Some(over(10)), Some(over(1))], 2),
        ([None, Some(over(1)), None], 2),
        ([Some(running(1)), Some(running(1)), Some(over(5))], 1),
    ] {
        let mut world = World::new();
        world.add(ResourceKind::Terminal, 1, None);
        for run in runs {
            let row = world.add(ResourceKind::AgentSession, 1, Some(0));
            row.launch = Some(agent("one"));
            row.activation = run;
        }
        world.add(ResourceKind::AgentSession, 1, Some(0)).launch = Some(agent(&long));
        let first = if first == 1 && key(1) > key(2) {
            2
        } else {
            first
        };
        let new = world.convert()?;
        let rows = &new.seed.rows;
        let id = |n| Checked::Ok(block(rows, key(n))?.external.clone());
        assert_eq!(id(first)?, Some(conversation_id("claude", "one")));
        assert_eq!(id(first)?.map(String::from).as_deref(), Some("claude:one"));
        for n in (1..=3).filter(|n| *n != first) {
            assert_eq!(id(n)?, None);
            let said = Note::SameConversation {
                block: text(key(n)),
                kept_by: text(key(first)),
            };
            assert!(new.report.notes.contains(&said), "{n}");
        }
        let hashed = String::from(id(4)?.ok_or("no id")?);
        // Fixed: the agent creator must come to the same.
        let hash = "1624a55c4c3e3f06be0f6db226ffe91d1da6eb026d4d1f2fa7a7edd54d1f5a5d";
        assert_eq!(hashed, format!("sha256:{hash}"));
        assert_eq!(rows.externals.len(), 2);
        // 1.x ended it with its terminal.
        let row = block(rows, key(first))?;
        assert_eq!(row.bound_to, Some(block_key(key(0))));
        assert!(row.runs_in.is_some_and(|at| at.block == block_key(key(0))));
    }
    Ok(())
}

#[test]
fn the_picture_and_the_tree_of_an_app_are_one_block() -> Checked {
    // Which of the two a tab shows, or both, or none.
    for shows in [&[0, 1][..], &[0, 2], &[1, 0, 2], &[0], &[2]] {
        let mut world = World::new();
        world.add(ResourceKind::Terminal, 1, None);
        world.add(ResourceKind::PixelSurface, 1, Some(0)).launch =
            Some(LaunchSpec::Surface(phux_core::resource::SurfaceLaunch {
                target: "App".to_owned(),
            }));
        world.add(ResourceKind::AccessibilityTree, 1, Some(0)).name = Some("the app".to_owned());
        world.tab(1, shows);
        let new = world.convert()?;
        let rows = &new.seed.rows;
        assert_eq!(rows.blocks.len(), 2, "{shows:?}");
        let app = block(rows, key(1))?;
        assert_eq!(app.name.as_deref(), Some("the app"));
        let shown = tab_blocks(rows).into_values().flatten();
        let shown = shown.filter(|b| *b == block_key(key(1))).count();
        let seen = shows.iter().any(|n| *n > 0);
        assert_eq!(shown, usize::from(seen), "{shows:?}");
        assert_eq!(app.detached.is_none(), seen);
        let options = &new.seed.payloads[&block_key(key(1))].options;
        assert_eq!(&options.bytes[..], br#"{"surface":{"target":"App"}}"#);
        assert_eq!(&*options.format, LAUNCH);
        let said = Note::PartOf {
            tree: text(key(2)),
            block: text(key(1)),
        };
        assert!(new.report.notes.contains(&said));
    }
    // Which belongs to which can't be told.
    let mut world = World::new();
    world.add(ResourceKind::Terminal, 1, None);
    world.add(ResourceKind::Terminal, 1, None);
    for (kind, parent) in [
        (ResourceKind::PixelSurface, 0),
        (ResourceKind::PixelSurface, 0),
        (ResourceKind::AccessibilityTree, 0),
        (ResourceKind::AccessibilityTree, 1),
    ] {
        world.add(kind, 1, Some(parent));
    }
    assert_eq!(world.convert()?.seed.rows.blocks.len(), 6);
    Ok(())
}

#[test]
fn only_what_phux_itself_keeps_running_is_left_out() -> Checked {
    let ours = &["/old/place/phux", "agent", "surface", "mirror", "App"][..];
    let system = Actor::system();
    for (argv, by, extra, gone) in [
        (ours, system.clone(), false, true),
        // Someone's own, in a session that happens to have the name.
        (ours, Actor::owner(), false, false),
        (&["vim"][..], system.clone(), false, false),
        (&[][..], system.clone(), false, false),
        // phux's own, with someone's pane beside it.
        (ours, system, true, false),
    ] {
        let mut world = World::new();
        world.ephemeral = true;
        let pane = world.add(ResourceKind::Terminal, 2, None);
        pane.launch = Some(terminal(argv, None));
        pane.provenance.created_by = by;
        world.add(ResourceKind::PixelSurface, 2, Some(0));
        if extra {
            world.add(ResourceKind::Terminal, 2, None);
        }
        world.tab(2, &[0, 1]);
        let new = world.convert()?;
        let rows = &new.seed.rows;
        assert_eq!(
            session_named(rows, "mirror-app").is_none(),
            gone,
            "{argv:?}"
        );
        assert_eq!(rows.blocks.is_empty(), gone);
        assert_eq!(rows.tabs.is_empty(), gone);
        let said = new.report.notes.iter().any(|note| {
            if gone {
                matches!(note, Note::Standing { blocks, .. } if blocks.len() == 2)
            } else {
                matches!(note, Note::NotStanding { .. })
            }
        });
        assert!(said, "{argv:?}: {:?}", new.report);
        // Without an entry it is a session like any other.
        let old = of(&world.org()?);
        let kept = convert(&old, &Standing::new())?;
        assert!(session_named(&kept.seed.rows, "mirror-app").is_some());
    }
    Ok(())
}

#[test]
fn a_block_keeps_the_number_people_know() -> Checked {
    let mut world = World::new();
    for (number, run) in [
        (Some(7), Some(over(1))),
        (Some(7), Some(running(1))),
        (None, None),
        (Some(u32::MAX - 200), None),
        (Some(0), None),
        (Some(3), None),
    ] {
        let row = world.add(ResourceKind::Terminal, 1, None);
        row.launch = Some(terminal(&[], number));
        row.activation = run;
    }
    if let Some(LaunchSpec::Terminal(launch)) = &mut world.resources[5].launch {
        // Of a pane that is gone.
        launch.parent = Some(50);
    }
    let org = world.org()?;
    let new = convert(&of(&org), &Standing::new())?;
    let rows = &new.seed.rows;
    let alias = |rows: &Rows, n| Checked::Ok(block(rows, key(n))?.alias.0);
    assert_eq!((alias(rows, 1)?, alias(rows, 5)?), (7, 3));
    for n in [0, 2, 3, 4] {
        assert!((51..55).contains(&alias(rows, n)?), "{n}");
    }
    assert_eq!(rows.next_alias, Alias(55));
    let said = new.report.notes.iter();
    let said = said.filter(|note| matches!(note, Note::Renumbered { .. }));
    assert_eq!(said.count(), 3);
    // A live server knows more than was stored, also of what is no terminal.
    let live = BTreeMap::from([(key(2), 60), (key(5), 61)]);
    let live = Old::of(&org, 1, live, "live".to_owned());
    let new = convert(&live, &Standing::new())?;
    let rows = &new.seed.rows;
    assert_eq!((alias(rows, 2)?, alias(rows, 5)?), (60, 61));
    assert!(rows.next_alias.0 > 61);
    Ok(())
}

#[test]
fn a_tab_with_too_many_levels_keeps_what_it_can() -> Checked {
    let mut world = World::new();
    let count = MAX_LAYOUT_DEPTH + 6;
    for _ in 0..count {
        world.add(ResourceKind::Terminal, 1, None);
    }
    world.tab(1, &(0..count).collect::<Vec<_>>());
    let new = world.convert()?;
    let rows = &new.seed.rows;
    assert_eq!(rows.blocks.len(), count);
    assert_eq!(rows.tabs[0].layout.depth(), MAX_LAYOUT_DEPTH);
    let out = rows.blocks.iter().filter(|block| block.detached.is_some());
    assert_eq!(out.count(), count - MAX_LAYOUT_DEPTH);
    let said = new.report.notes.iter().any(|note| {
        matches!(note, Note::TooDeep { blocks, .. } if blocks.len() == count - MAX_LAYOUT_DEPTH)
    });
    assert!(said);
    assert!(matches!(rows.tabs[0].layout, Layout::Split(_)));
    Ok(())
}

#[test]
fn who_opened_a_block_is_what_1x_said_and_no_more() -> Checked {
    let mut world = World::new();
    world.add(ResourceKind::Terminal, 1, None);
    let row = world.add(ResourceKind::Terminal, 1, Some(0));
    row.provenance.created_by = Actor {
        principal: PrincipalId::Credential("robot".to_owned()),
        client: Some("phux-cli/0.186".to_owned()),
        on_behalf_of: Some(PrincipalId::Owner),
    };
    row.launch = Some(terminal(
        &["/usr/local/bin/phux", "agent", "app", "run", "textedit"],
        None,
    ));
    let new = world.convert()?;
    let row = block(&new.seed.rows, key(1))?;
    assert!(is_principal(row));
    assert_eq!(row.started_by.label.as_deref(), Some("robot"));
    assert_eq!(row.started_by.evidence.known(), Some(&Evidence::Imported));
    assert_eq!(row.bound_to, None);
    assert_eq!((new.report.opened_from, new.report.on_behalf), (1, 1));
    let said = Note::OldCommand {
        block: text(key(1)),
        command: "phux agent app run".to_owned(),
    };
    assert!(new.report.notes.contains(&said), "{:?}", new.report.notes);
    Ok(())
}

/// What a later 1.x added is kept as it was, and nothing is guessed about it.
#[test]
fn what_only_a_later_1x_knows_is_kept() -> Checked {
    let mut world = World::new();
    for _ in 0..3 {
        world.add(ResourceKind::Terminal, 1, None).activation = Some(running(4));
    }
    world.add(ResourceKind::Document, 1, Some(0));
    world.tab(1, &[0, 1, 2]);
    let dir = tempfile::tempdir()?;
    let path = stored(&world.org()?, dir.path())?;
    let db = rusqlite::Connection::open(&path)?;
    let row = |n: usize| -> Checked<String> {
        let sql = "SELECT record FROM resources WHERE key = ?1";
        Ok(db.query_row(sql, [key(n).as_bytes().as_slice()], |row| row.get(0))?)
    };
    let put = |n: usize, text: &str| -> Checked {
        let sql = "UPDATE resources SET record = ?1 WHERE key = ?2";
        let key = key(n);
        let args = rusqlite::params![text, key.as_bytes().as_slice()];
        assert_eq!(db.execute(sql, args)?, 1);
        Ok(())
    };
    let kind = row(0)?.replace(r#""kind":"terminal""#, r#""kind":"web_page","more":[1]"#);
    put(0, &kind)?;
    let launch = r#"{"vm":{"image":"x","b":1,"a":2}}"#;
    put(
        1,
        &row(1)?.replace(r#""launch":null"#, &format!(r#""launch":{launch}"#)),
    )?;
    let new = convert(&Old::read(&path, "t".to_owned())?, &Standing::new())?;
    let rows = &new.seed.rows;

    let page = block(rows, key(0))?;
    assert_eq!(page.made_by.creator.as_str(), "unknown.v1");
    assert_eq!(page.made_by.flavor.as_str(), "web-page");
    let facts = Facts {
        can_be_bound_to: true,
        ..Facts::UNSEEN
    };
    assert_eq!(page.facts.known, facts);
    assert_eq!(
        page.run.as_ref().map(|run| run.state),
        Some(RunState::Running)
    );
    assert_eq!(page.home, Home::Here);
    let options = |n| new.seed.payloads[&block_key(key(n))].options.clone();
    assert_eq!(
        (&*options(0).format, &options(0).bytes[..]),
        (ROW, kind.as_bytes())
    );
    assert_eq!(
        (&*options(1).format, &options(1).bytes[..]),
        (LAUNCH, launch.as_bytes())
    );
    assert_eq!(block(rows, key(3))?.bound_to, Some(block_key(key(0))));
    assert_eq!(tab_blocks(rows).into_values().flatten().count(), 3);
    let said = new.report.to_string();
    assert!(said.contains("\"web_page\"") && said.contains("only a later 1.x knows how"));

    // Damage is not news.
    for damaged in [
        kind.replace(r#""revision":1"#, r#""revision":"x""#),
        kind.replace(r#""kind":"web_page""#, r#""kind":7"#),
        row(2)?.replace(r#""launch":null"#, r#""launch":{"terminal":7}"#),
        row(2)?.replace(r#""state":"running""#, r#""state":"flying""#),
        "{".to_owned(),
    ] {
        put(2, &damaged)?;
        let refused = Old::read(&path, "t".to_owned());
        assert!(
            matches!(refused, Err(super::super::Error::Record { .. })),
            "{damaged}"
        );
    }
    Ok(())
}

#[test]
fn what_is_no_1x_store_is_refused() -> Checked {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("v1.sqlite3");
    let read = || Old::read(&path, "t".to_owned());
    assert!(matches!(read(), Err(super::super::Error::Sqlite(_))));
    assert!(!path.exists());
    drop(SqliteOrgStore::open(&path)?);
    assert!(matches!(read(), Err(super::super::Error::Empty)));
    let db = rusqlite::Connection::open(&path)?;
    for schema in [0, 2] {
        db.pragma_update(None, "user_version", schema)?;
        assert!(matches!(read(), Err(super::super::Error::Schema(found)) if found == schema));
    }
    Ok(())
}
