//! What a 2.0 server that never ran takes over.

use phux_core::block::RunState;
use phux_core::*;

use super::lifelike::desk;
use super::org::resource_key as key;
use super::world::{World, agent, over, running, terminal};
use super::*;
use crate::migrate::arrive::only_terminals;

fn arrived(old: &Old) -> Checked<Arrived> {
    Ok(only_terminals(convert(old, &standing())?))
}

/// The store that is made of it needs no mending.
fn stored(arrived: &Arrived) -> Checked<Model> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("v2.sqlite3");
    drop(Store::create(&path, &arrived.seed, Stamp(1))?);
    let opened = Store::open(&path, Stamp(2))?;
    assert!(!opened.mended && opened.unseen.is_empty());
    Ok(opened.model)
}

#[test]
fn a_week_of_work_comes_along_without_what_2_0_has_no_place_for() -> Checked {
    let arrived = arrived(&desk()?)?;
    let model = stored(&arrived)?;
    assert_eq!(model.blocks().count(), arrived.along.panes);
    let along = Along {
        sessions: 4,
        tabs: 6,
        panes: 8,
        elsewhere: 1,
        others: 2,
    };
    assert_eq!(arrived.along, along);
    // Whatever may run there never ran here, so nothing here ends it.
    let running = |block: &Block| {
        let run = block.run.as_deref();
        run.is_some_and(|run| run.state.may_be_running())
    };
    assert!(!model.blocks().any(running));
    let ended = |block: &&Block| {
        let run = block.run.as_deref();
        run.is_some_and(|run| run.state == RunState::Ended)
    };
    assert_eq!(model.blocks().filter(ended).count(), 1, "the old agent");
    Ok(())
}

/// Only where nothing says that more ran in it.
#[test]
fn a_shell_in_which_an_agent_talked_is_no_mere_shell() -> Checked {
    let mut world = World::new();
    let launches = [
        TerminalLaunch::default(),
        TerminalLaunch {
            restore: Some(b"vim".to_vec()),
            ..TerminalLaunch::default()
        },
        TerminalLaunch {
            resume: Some(ResumeToken {
                app: "claude".to_owned(),
                token: "one".to_owned(),
            }),
            ..TerminalLaunch::default()
        },
    ];
    for launch in launches {
        let row = world.add(ResourceKind::Terminal, 1, None);
        row.launch = Some(LaunchSpec::Terminal(launch));
        row.activation = Some(running(1));
    }
    let row = world.add(ResourceKind::AgentSession, 1, Some(2));
    row.launch = Some(agent("one"));
    let row = world.add(ResourceKind::Terminal, 1, None);
    row.launch = Some(terminal(&["true"], None));
    row.activation = Some(over(1));
    let arrived = arrived(&of(&world.org()?))?;
    let is_shell = |n| {
        arrived
            .panes
            .get(&block_key(key(n)))
            .map(|pane| pane.is_shell)
    };
    assert_eq!(
        [0, 1, 2].map(is_shell),
        [Some(true), Some(false), Some(false)]
    );
    assert_eq!(is_shell(3), None, "a conversation is no pane");
    assert_eq!(arrived.along.others, 0);
    stored(&arrived)?;
    Ok(())
}
