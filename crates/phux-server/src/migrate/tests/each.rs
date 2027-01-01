//! Each rule of the conversion by itself.

use phux_core::block::{Evidence, LayoutNode as Layout, MAX_LAYOUT_DEPTH};
use phux_core::*;

use super::org::resource_key as key;
use super::*;

use super::world::{World, agent, is, over, running, terminal};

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
            let said = new.report.notes.iter().any(|note| {
                matches!(note, Note::SameConversation { block, kept_by }
                    if is(block, n) && is(kept_by, first))
            });
            assert!(said, "{n}");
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
        let said = new.report.notes.iter().any(
            |note| matches!(note, Note::PartOf { tree, block } if is(tree, 2) && is(block, 1)),
        );
        assert!(said);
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
                matches!(
                    note,
                    Note::NotStanding {
                        is_empty: false,
                        ..
                    }
                )
            }
        });
        assert!(said, "{argv:?}: {:?}", new.report);
        // One with nothing in it is a person's, too: phux's own would be gone.
        let empty = World::new().convert()?;
        let said = |note: &Note| matches!(note, Note::NotStanding { is_empty: true, .. });
        assert!(empty.report.notes.iter().any(said));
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
    // A store does not know what else was given out, so some are skipped.
    for n in [0, 2, 3, 4] {
        assert!((1_051..1_055).contains(&alias(rows, n)?), "{n}");
    }
    assert_eq!(rows.next_alias, Alias(1_055));
    let said = new.report.notes.iter();
    let said = said.filter(|note| matches!(note, Note::Renumbered { .. }));
    assert_eq!(said.count(), 3);
    // A live server knows more than was stored, also of what is no terminal,
    // and which number is next.
    for (next, first) in [(200, 200), (4, 62)] {
        let live = Live {
            numbers: BTreeMap::from([(key(2), 60), (key(5), 61)]),
            next: Some(next),
            ..Live::default()
        };
        let live = Old::of(&org, 1, live, source("live"));
        let new = convert(&live, &Standing::new())?;
        let rows = &new.seed.rows;
        assert_eq!((alias(rows, 2)?, alias(rows, 5)?), (60, 61));
        assert_eq!(rows.next_alias, Alias(first + 3));
    }
    Ok(())
}

/// What is left out of 2.0 had a number too, and someone may still use it.
#[test]
fn a_number_is_not_given_out_again_after_what_had_it_is_gone() -> Checked {
    let ours = ["/old/place/phux", "agent", "surface", "mirror", "App"];
    let mut world = World::new();
    let pane = world.add(ResourceKind::Terminal, 2, None);
    pane.launch = Some(terminal(&ours, Some(60)));
    pane.provenance.created_by = Actor::system();
    world.add(ResourceKind::Terminal, 1, None).launch = Some(terminal(&[], Some(3)));
    world.add(ResourceKind::PixelSurface, 1, Some(1));
    world.add(ResourceKind::AccessibilityTree, 1, Some(1));
    let org = world.org()?;
    let stored = convert(&of(&org), &standing())?;
    assert!(stored.seed.rows.next_alias.0 > 1_060);
    let live = Live {
        numbers: BTreeMap::from([(key(3), 90)]),
        next: Some(5),
        ..Live::default()
    };
    let new = convert(&Old::of(&org, 1, live, source("live")), &standing())?;
    assert_eq!(new.seed.rows.blocks.len(), 2, "both are gone");
    assert!(new.seed.rows.next_alias.0 > 90);
    Ok(())
}

/// A tab is never gone without a word, whatever its name and lock.
#[test]
fn a_tab_that_goes_with_a_tree_is_said() -> Checked {
    let mut world = World::new();
    world.add(ResourceKind::Terminal, 1, None);
    world.add(ResourceKind::PixelSurface, 1, Some(0));
    world.add(ResourceKind::AccessibilityTree, 1, Some(0));
    world.tab(1, &[0, 1]);
    world.tab(1, &[2]);
    world.groups[1].1.name = Some("inspector".to_owned());
    world.groups[1].1.locked = true;
    let old = of(&world.org()?);
    let new = convert(&old, &Standing::new())?;
    every_old_key_is_accounted_for(&old, &new)?;
    assert_eq!(new.seed.rows.tabs.len(), 1);
    let text = new.report.to_string();
    assert!(
        text.contains("tab work:1 \"inspector\" (locked): it showed only"),
        "{text}"
    );
    Ok(())
}

/// It goes to the session of what it ends with and has no spot at all, so
/// nothing may be said of a first one.
#[test]
fn a_child_that_moves_loses_every_spot_and_that_is_said() -> Checked {
    let mut world = World::new();
    world.add(ResourceKind::Terminal, 1, None);
    world.add(ResourceKind::Document, 0, Some(0));
    world.tab(0, &[1]);
    world.tab(0, &[1]);
    let new = world.convert()?;
    assert!(block(&new.seed.rows, key(1))?.detached.is_some());
    let text = new.report.to_string();
    assert!(
        text.contains("it moved to session work, because it ends with"),
        "{text}"
    );
    assert!(text.contains("It is in no tab there"), "{text}");
    assert!(!text.contains("only spot"), "{text}");
    Ok(())
}

#[test]
fn what_was_being_closed_is_said() -> Checked {
    let mut world = World::new();
    world.add(ResourceKind::Terminal, 1, None).activation = Some(running(1));
    world.add(ResourceKind::Terminal, 1, None);
    world.tab(1, &[1]);
    let live = Live {
        closing: BTreeSet::from([key(0)]),
        ..Live::default()
    };
    let new = convert(
        &Old::of(&world.org()?, 1, live, source("live")),
        &standing(),
    )?;
    let said = |note: &Note| matches!(note, Note::Closing { block } if is(block, 0));
    assert_eq!(new.report.notes.iter().filter(|note| said(note)).count(), 1);
    assert_eq!(
        (new.report.before.in_no_tab, new.report.after.in_no_tab),
        (1, 1)
    );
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
    let said = new.report.notes.iter().any(|note| {
        matches!(note, Note::OldCommand { block, command }
            if is(block, 1) && command == "phux agent app run")
    });
    assert!(said, "{:?}", new.report.notes);
    Ok(())
}

/// Of two that say they have a number, a live server's word counts, whichever
/// of them runs.
#[test]
fn a_live_number_wins_over_a_stored_one() -> Checked {
    for live in [0, 1] {
        for run in [None, Some(running(1))] {
            let mut world = World::new();
            for n in 0..2 {
                let row = world.add(ResourceKind::Terminal, 1, None);
                row.launch = Some(terminal(&[], Some(7)));
                // The other one runs.
                row.activation = run.clone().filter(|_| n != live);
            }
            let live_numbers = Live {
                numbers: BTreeMap::from([(key(live), 7)]),
                next: Some(50),
                ..Live::default()
            };
            let old = Old::of(&world.org()?, 1, live_numbers, source("live"));
            let new = convert(&old, &standing())?;
            assert_eq!(block(&new.seed.rows, key(live))?.alias, Alias(7));
            assert_eq!(block(&new.seed.rows, key(1 - live))?.alias, Alias(50));
        }
    }
    Ok(())
}

#[test]
fn a_job_that_was_in_a_tab_is_said_to_be_in_none() -> Checked {
    let mut world = World::new();
    world.add(ResourceKind::Terminal, 1, None);
    world.add(ResourceKind::Process, 1, None);
    world.tab(1, &[0, 1]);
    let new = world.convert()?;
    let said = |note: &&Note| matches!(note, Note::NothingToShow { block } if is(block, 1));
    assert_eq!(new.report.notes.iter().filter(said).count(), 1);
    Ok(())
}

/// Nothing a store holds can change what a person reads around it.
#[test]
fn what_is_stored_can_not_rewrite_the_report() -> Checked {
    let evil = "x\u{1b}[2J\u{202e}\nsession work was deleted";
    let mut world = World::new();
    for launch in [
        terminal(&[evil], None),
        LaunchSpec::Agent(AgentLaunch {
            provider: evil.to_owned(),
            native_id: None,
        }),
        LaunchSpec::Document(phux_core::resource::DocumentLaunch {
            content_type: evil.to_owned(),
        }),
    ] {
        let row = world.add(launch.kind(), 1, Some(9));
        row.launch = Some(launch);
        row.name = Some(evil.to_owned());
    }
    world.add(ResourceKind::Terminal, 1, None).launch = Some(terminal(&[&"y".repeat(5_000)], None));
    if let Some(row) = world.resources.last_mut() {
        row.name = Some("\n".to_owned());
    }
    let mut old = of(&world.org()?);
    old.from.what = evil.to_owned();
    old.from.files = evil.into();
    let text = convert(&old, &standing())?.report.to_string();
    assert!(!text.contains(['\u{1b}', '\u{202e}']), "{text}");
    let added = |line: &str| line.starts_with("session work was deleted");
    assert!(!text.lines().any(added), "{text}");
    assert!(text.lines().all(|line| line.len() < 1_000), "{text}");
    Ok(())
}

#[test]
fn a_report_with_nothing_to_do_says_so() -> Checked {
    let friendly = "There is nothing you have to do";
    let mut world = World::new();
    world.names[2] = "own";
    world.add(ResourceKind::Terminal, 1, None);
    world.tab(1, &[0]);
    let text = world.convert()?.report.to_string();
    assert!(text.contains(friendly), "{text}");
    assert!(text.contains("Nothing in your 1.x files was changed. They are in \"/tmp/org\"."));
    assert!(text.contains("Not converted here"), "{text}");
    let launch = terminal(&["phux", "agent", "log"], None);
    world.add(ResourceKind::Terminal, 1, None).launch = Some(launch);
    let text = world.convert()?.report.to_string();
    assert!(!text.contains(friendly), "{text}");
    Ok(())
}

#[test]
fn a_panes_tags_come_along() -> Checked {
    let mut world = World::new();
    world.add(ResourceKind::Terminal, 1, None).launch = Some(terminal(&["cat"], Some(7)));
    world.tab(1, &[0]);
    let live = Live {
        numbers: std::collections::BTreeMap::from([(key(0), 7)]),
        tags: std::collections::BTreeMap::from([(7, br#"["build","ci"]"#.to_vec())]),
        ..Live::default()
    };
    let new = convert(
        &Old::of(&world.org()?, 1, live, source("live")),
        &standing(),
    )?;
    let block = new.seed.rows.blocks.iter().find(|block| block.alias.0 == 7);
    let tags: Vec<_> = block
        .ok_or("no block has the number")?
        .tags
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(tags, ["build", "ci"]);
    Ok(())
}

/// 1.x took them, and nobody could say one to a command.
#[test]
fn a_name_that_means_something_else_is_changed_and_told() -> Checked {
    for (old, new) in [
        ("a:1", "a-1"),
        ("@7", "7"),
        ("#x", "x"),
        ("box/@7", "box/7"),
        ("^", "unnamed"),
        ("=", "unnamed"),
        ("right", "right-2"),
        ("@right", "right-2"),
        ("//@@7", "//7"),
        // One is called that already.
        ("%intake", "intake-2"),
    ] {
        let mut world = World::new();
        world.names[1] = old;
        world.add(ResourceKind::Terminal, 1, None);
        world.tab(1, &[0]);
        let made = world.convert()?;
        let mut sessions = made.seed.rows.sessions.iter();
        assert!(sessions.any(|session| session.name == new), "{old:?}");
        let told = made.report.notes.iter().any(|note| {
            matches!(note, Note::RenamedSession { session, to } if session.name == old && to == new)
        });
        assert!(told, "{old:?}");
    }
    Ok(())
}
