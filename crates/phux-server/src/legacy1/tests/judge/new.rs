//! What a block model says, in the same plain words.
//!
//! Reads the records themselves and none of the model's own answers about
//! where a block is.

use std::collections::BTreeMap;

use phux_core::block::{
    ActsFor, Axis, Block, BlockKey, Evidence, Home, LayoutNode, Model, OnEnd, Open, Outcome, Party,
    RunState, Stack, Why,
};
use phux_core::{Key16, SessionLifetime};

use super::Kind;
use super::plain::{
    Area, Ending, Facts, Name, Pane, Place, Program, Run, Server, Session, Shown, State, Tab, What,
};

pub(super) fn describe(model: &Model) -> Server<u16> {
    let blocks: BTreeMap<BlockKey, &Block> = model.blocks().map(|b| (b.key, b)).collect();
    let mut sessions = BTreeMap::new();
    for row in model.sessions() {
        let tabs = row.tabs.iter().filter_map(|key| model.tab(*key));
        let tabs = tabs.map(|tab| Tab {
            id: tab.key.to_bytes(),
            name: tab.name.clone(),
            locked: tab.locked,
            area: area(&blocks, &tab.layout),
        });
        sessions.insert(
            row.key.to_bytes(),
            Session {
                name: Name::Plain(row.name.clone()),
                ends_when_empty: row.lifetime == SessionLifetime::Ephemeral,
                awaiting: row.awaiting,
                attrs: row.attrs.known.clone(),
                tabs: tabs.collect(),
                may_be_gone: false,
            },
        );
    }
    let shown = sessions.values().flat_map(|row: &Session<u16>| &row.tabs);
    let shown: Vec<_> = shown.flat_map(|tab| tab.area.shown()).cloned().collect();
    let own = blocks.values().filter(|block| !is_remote(block));
    let panes = own.map(|block| {
        let key = block.key.to_bytes();
        let in_tab = shown.iter().any(|shown| shown.what == What::Pane(key));
        (key, pane(block, in_tab))
    });
    // A remote entry that is in no tab is one nobody asked for.
    let remotes = blocks.values().filter(|block| is_remote(block));
    let loose = remotes.filter(|block| {
        let mut shown = shown.iter();
        !shown.any(|shown| shown.id == block.key.to_bytes())
    });
    let loose = loose.map(|_| Kind::RemoteEntry);
    let guessed = blocks.values().flat_map(|block| guesses(block));
    let guessed = guessed.chain(loose).collect();
    Server {
        intake: model.intake().to_bytes(),
        panes: panes.collect(),
        sessions,
        guessed,
        waiting: model.closes().count() + model.stops().count() + model.owed().count(),
    }
}

const fn is_remote(block: &Block) -> bool {
    matches!(block.home, Home::Unmatched { .. })
}

/// Who started a pane, whose work it does, its creator's own id for it and
/// what it runs in: 1.x has none of these in a form that can be trusted.
fn guesses(block: &Block) -> Vec<Kind> {
    let who = &block.started_by;
    let started =
        who.party != Open::Known(Party::Unknown) && who.evidence != Open::Known(Evidence::Imported);
    let elsewhere = matches!(block.home, Home::On(_)) || (is_remote(block) && block.run.is_some());
    let all = [
        (started, Kind::GuessedStarter),
        (
            block.acts_for != Open::Known(ActsFor::Unknown),
            Kind::GuessedRole,
        ),
        (block.external.is_some(), Kind::GuessedId),
        (elsewhere, Kind::GuessedHome),
    ];
    let said = all.into_iter().filter(|(said, _)| *said);
    said.map(|(_, kind)| kind).collect()
}

fn area(blocks: &BTreeMap<BlockKey, &Block>, node: &LayoutNode<Stack>) -> Area<u16> {
    match node {
        LayoutNode::Leaf(stack) => {
            let strip = stack.blocks().iter().map(|key| {
                let home = blocks.get(key).map(|block| &block.home);
                let what = match home {
                    Some(Home::Unmatched { host_name, old_id }) => {
                        What::Remote(host_name.clone(), *old_id)
                    }
                    _ => What::Pane(key.to_bytes()),
                };
                let id = key.to_bytes();
                Shown { what, id }
            });
            let front = stack.default_front();
            let front = stack.blocks().iter().position(|key| *key == front);
            Area::Spot {
                strip: strip.collect(),
                front: front.unwrap_or(usize::MAX),
            }
        }
        LayoutNode::Split(split) => Area::Cut {
            side_by_side: split.axis == Axis::Row,
            divider: split.share.get(),
            first: Box::new(area(blocks, &split.first)),
            second: Box::new(area(blocks, &split.second)),
        },
    }
}

fn pane(block: &Block, in_tab: bool) -> Pane {
    let why = block.detached.as_ref().map(|detached| &detached.known.why);
    let facts = &block.facts.known;
    Pane {
        session: block.session.to_bytes(),
        parent: block.bound_to.map(Key16::to_bytes),
        runs_in: vec![block.runs_in.map(|other| other.block.to_bytes())],
        name: block.name.clone(),
        program: program(block),
        kept: block.on_end == OnEnd::Keep,
        facts: Facts {
            may_be_shown: facts.placeable,
            needs_parent: facts.needs_binding,
            may_have_children: facts.can_be_bound_to,
            may_run_again: facts.can_run_again,
        },
        shown: match (in_tab, why) {
            (true, None) => Place::InTab,
            (false, Some(Open::Known(Why::NoView))) => Place::NothingToShow,
            (false, Some(Open::Known(Why::NotPlaced))) => Place::NotPlaced,
            _ => Place::Otherwise,
        },
        run: block.run.as_ref().map(|run| self::run(&run.known)),
    }
}

fn program(block: &Block) -> Program {
    let made_by = &block.made_by.known;
    match (made_by.creator.as_str(), made_by.flavor.as_str()) {
        ("phux.terminal", "shell") => Program::Shell,
        ("phux.terminal", "command") => Program::Command,
        ("phux.agent", "conversation") => Program::Conversation,
        ("phux.app", _) => Program::App,
        ("phux.file", "document") => Program::Document,
        ("phux.job", "command") => Program::Job,
        _ => Program::Other,
    }
}

fn run(row: &phux_core::block::Run) -> Run {
    let ended = row.outcome.as_ref().map(|outcome| match outcome {
        Open::Known(Outcome::Exited { code }) => Ending::Code(*code),
        Open::Known(Outcome::Signaled { signal }) => Ending::Signal(*signal),
        Open::Known(Outcome::Finished { ok: false }) => Ending::Unsaid,
        Open::Known(Outcome::Unobserved) => Ending::NobodySaw,
        Open::Known(Outcome::NotStarted { stage, errno }) => {
            Ending::NeverStarted(stage.clone(), *errno)
        }
        Open::Known(Outcome::Finished { ok: true }) | Open::Unknown(_) => Ending::Other,
    });
    let process = row.proc.as_ref().map(|proc| {
        let proc = &proc.known;
        (proc.pid, proc.pgid, proc.start_raw, proc.boot_id)
    });
    Run {
        number: row.id.get(),
        state: match row.state {
            RunState::Starting => State::Starting,
            RunState::Running => State::Running,
            RunState::Stopping => State::Stopping,
            RunState::Lost => State::Lost,
            RunState::Ended => State::Ended,
            RunState::Failed => State::NeverStarted,
        },
        ended: ended.into_iter().collect(),
        at: row.ended.map(phux_core::Stamp::as_millis),
        process,
    }
}
