//! What 1.x is told of a change that started in the model.

use phux_core::arrangement::locked_tab_closed_by;
use phux_core::block::{BlockKey, CloseTarget, Model, Op, PlaceAt, Refusal, Side, Tab};
use phux_core::{
    Actor, Arrangement, Command, EntryRef, FreshKeys, Group, OperationId, Org, SequentialKeys,
    SessionKey, Stamp, apply,
};

use super::super::give::groups;
use super::super::given::Asker;
use super::super::take::{Reader, share, take};
use super::random::Seen;
use super::world::{Dice, World};

/// The model of an organization, and what asks it for closes. One asker for
/// all of a test's requests: each needs an id of its own.
struct Closing<'a> {
    org: &'a Org,
    model: Model,
    asker: Asker,
}

impl<'a> Closing<'a> {
    fn new(org: &'a Org) -> Result<Self, String> {
        Ok(Self {
            org,
            model: Model::load(take(org)).map_err(|broken| format!("{broken:?}"))?,
            asker: Asker::new(org.instance(), Stamp(5)),
        })
    }

    fn read(&self) -> Reader<'a> {
        Reader { org: self.org }
    }

    /// Close a block for a while. Returns the close, or none if a locked tab
    /// keeps the block, as 1.x has it too.
    fn close(&mut self, block: BlockKey) -> Result<Option<OperationId>, String> {
        let had: Vec<_> = self.model.closes().map(|close| close.close).collect();
        let op = Op::Close {
            target: CloseTarget::Block(block),
            undo_for_ms: 1000,
            only_if_empty: false,
            force: false,
        };
        match self.asker.ask(&mut self.model, op, None, &[]) {
            Err(refused) if matches!(refused.1, Refusal::TabLocked(_)) => return Ok(None),
            asked => asked.map_err(|refused| format!("{refused:?}"))?,
        }
        let mut closes = self.model.closes().map(|close| close.close);
        let new = closes.find(|close| !had.contains(close));
        new.map(Some).ok_or_else(|| "no close waits".to_owned())
    }

    fn undo(&mut self, close: OperationId) -> Result<(), String> {
        let op = Op::UndoClose { close: Some(close) };
        let asked = self.asker.ask(&mut self.model, op, None, &[]);
        asked.map_err(|refused| format!("{refused:?}"))
    }

    fn given(&self, session: SessionKey, known: &[&[Group]]) -> Option<Vec<Group>> {
        groups(&self.model, self.read(), session, known)
    }

    fn drawn(&self, session: SessionKey) -> Vec<Tab> {
        let row = self.model.session(session);
        let tabs = row.map_or(&[][..], |row| &row.tabs).iter();
        tabs.filter_map(|key| {
            Some(Tab {
                layout: self.model.drawn(*key)?,
                ..self.model.tab(*key)?.clone()
            })
        })
        .collect()
    }
}

/// Every session of an organization with a layout.
fn layouts(org: &Org) -> Vec<(SessionKey, Arrangement)> {
    let row = |row: &phux_core::Session| {
        let layout = org.arrangement(&row.arrangement?)?;
        (!layout.groups.is_empty()).then(|| (row.key, layout.clone()))
    };
    org.sessions().filter_map(row).collect()
}

fn debug<T: std::fmt::Debug>(what: &str, is: &T, want: &T) -> Result<(), String> {
    let (is, want) = (format!("{is:?}"), format!("{want:?}"));
    if is == want {
        return Ok(());
    }
    Err(format!("{what}\n  is   {is}\n  want {want}"))
}

/// 1.x takes `groups` as the layout and stores it as it is.
fn accepts(org: &Org, now: &Arrangement, groups: &[Group]) -> Result<(), String> {
    let mut keys = SequentialKeys::new(*b"accepted");
    let command = Command {
        operation: OperationId::from_bytes(keys.fresh()),
        op: phux_core::Op::ArrangementReplace {
            owner: now.owner,
            expected: now.revision,
            groups: groups.to_vec(),
            slot_tabs: true,
        },
    };
    let applied = apply(org, &command, &Actor::owner(), Stamp(5), &mut keys);
    let applied = applied.map_err(|refused| format!("1.x refused: {refused}"))?;
    let mut org = org.clone();
    org.commit(&applied.transition);
    let stored = org.arrangement(&now.key).map(|row| &*row.groups);
    debug("stored", &stored, &Some(groups))
}

/// What closing in the model does to the layout 1.x has, against what 1.x
/// does itself today when it takes the same panes out.
#[derive(Default)]
struct Saw {
    closed: usize,
    whole_tabs: usize,
    unlike_1x: usize,
    refused: usize,
    left_out: usize,
}

fn closes_and_comes_back(world: &mut World, saw: &mut Saw) -> Result<(), String> {
    let org = world.org.clone();
    for (session, before) in layouts(&org) {
        let mut closing = Closing::new(&org)?;
        if closing.model.session(session).is_none() {
            // It lists only children whose parent is elsewhere.
            assert_eq!(closing.given(session, &[&before.groups]), None);
            continue;
        }
        // Nothing closed: 1.x keeps what it has, to the last bit.
        let now = closing.given(session, &[&before.groups]);
        debug("nothing closed", &now.as_ref(), &Some(&before.groups))?;

        let tabs = closing.drawn(session);
        let all = tabs.iter().flat_map(Tab::blocks);
        let picked: Vec<_> = all.filter(|_| world.dice.one_in(3)).collect();
        let mut closes = Vec::new();
        for block in &picked {
            // One bound to another that was closed goes with it.
            if !closing.model.is_closing(*block) {
                closes.extend(closing.close(*block)?);
            }
        }
        if closes.is_empty() {
            continue;
        }
        saw.closed += 1;
        let gone = |key: phux_core::ResourceKey| {
            closing
                .model
                .is_closing(BlockKey::from_bytes(*key.as_bytes()))
        };
        let mut pruned = before.clone();
        for key in before.resources() {
            if gone(key) {
                pruned.prune(key);
            }
        }
        let given = closing
            .given(session, &[&before.groups])
            .ok_or("nothing was given")?;
        saw.whole_tabs += usize::from(given.len() < before.groups.len());
        let layout = closing.read().layout_of(session, &before.groups);
        // 1.x can't take an entry from another host out by itself.
        let elsewhere = picked.iter().any(|block| {
            let block = closing.model.block(*block);
            block.is_some_and(|block| block.borrowed)
        });
        saw.left_out += usize::from(!layout.left_out.is_empty());
        if elsewhere {
            saw.unlike_1x += 1;
        } else {
            debug("closed", &given, &pruned.groups)?;
        }

        let closing_now: Vec<_> = before
            .resources()
            .into_iter()
            .filter(|k| gone(*k))
            .collect();
        if let Err(why) = accepts(&org, &before, &given) {
            // Only what 1.x would not close either: the last pane of a locked
            // tab, already stopping. The model lets that one go.
            if locked_tab_closed_by(&org, &closing_now).is_none() {
                return Err(format!("{why}: {given:?}"));
            }
            saw.refused += 1;
        }

        // Undone one by one, in any order, it is back as it was.
        while !closes.is_empty() {
            let at = usize::from(world.dice.one_in(2)) * (closes.len() - 1);
            closing.undo(closes.remove(at))?;
            let known: [&[Group]; 2] = [&given, &before.groups];
            let now = closing
                .given(session, &known)
                .ok_or("an undo gave nothing")?;
            let is = closing.read().layout_of(session, &now).tabs;
            let said = |tabs: Vec<Tab>| -> Vec<_> {
                let said = |tab: Tab| (tab.key, tab.name, tab.locked, tab.layout);
                tabs.into_iter().map(said).collect()
            };
            debug("undone", &said(is), &said(closing.drawn(session)))?;
            if closes.is_empty() && layout.left_out.is_empty() {
                debug("all undone", &now, &before.groups)?;
            }
        }
    }
    Ok(())
}

#[test]
fn a_close_that_starts_in_the_model_gives_1x_what_1x_would_have() -> Result<(), String> {
    let mut saw = Saw::default();
    for seed in 0..60 {
        let mut world = World::new(seed);
        for _ in 0..4 {
            let went = world.go(15, &mut Seen::default());
            let went = went.and_then(|()| closes_and_comes_back(&mut world, &mut saw));
            went.map_err(|why| format!("seed {seed}: {why}"))?;
        }
    }
    let Saw {
        closed,
        whole_tabs,
        unlike_1x,
        refused,
        left_out,
    } = saw;
    let compared = closed - unlike_1x;
    assert!(
        compared > 60 && whole_tabs > 50 && left_out > 20 && refused < closed / 4,
        "{closed} {whole_tabs} {unlike_1x} {refused} {left_out}"
    );
    Ok(())
}

/// Move and rename things in a session, some of it refused.
fn rearrange(closing: &mut Closing<'_>, session: SessionKey, dice: &mut Dice) -> Option<()> {
    let tabs = closing.drawn(session);
    let open: Vec<_> = tabs.iter().flat_map(Tab::blocks).collect();
    for _ in 0..2 {
        let block = dice.of(&open)?;
        let at = PlaceAt::Beside {
            block: dice.of(&open)?,
            side: dice.of(&[Side::Left, Side::Right, Side::Above, Side::Below])?,
            share: None,
        };
        let tab = dice.of(&tabs)?.key;
        let rename = Op::TabRename {
            tab,
            name: Some("renamed".to_owned()),
        };
        let first = Op::TabMove {
            tab,
            to: session,
            index: 0,
        };
        let place = Op::Place { block, at };
        let op = dice.of(&[rename, first, place.clone(), place])?;
        let _refused = closing.asker.ask(&mut closing.model, op, None, &[]);
    }
    Some(())
}

fn ratios(groups: &[Group]) -> Vec<f32> {
    let mut all = Vec::new();
    for group in groups {
        let mut tree = group.tree.clone();
        tree.for_each_ratio_mut(&mut |ratio| all.push(*ratio));
    }
    all
}

/// The model has moved on while a close waits. What it says is written, and
/// all the rest is as 1.x had it: dividers to the last bit, and what the model
/// has no place for. Where both can't be had nothing is given.
#[test]
fn a_layout_rearranged_while_a_close_waits_loses_nothing() -> Result<(), String> {
    let (mut given, mut without) = (0, 0);
    for seed in 0..120 {
        let mut world = World::new(seed);
        world.go(40, &mut Seen::default())?;
        let org = world.org.clone();
        for (session, before) in layouts(&org) {
            let mut closing = Closing::new(&org)?;
            let blocks: Vec<_> = closing
                .drawn(session)
                .iter()
                .flat_map(Tab::blocks)
                .collect();
            if blocks.len() < 3 {
                continue;
            }
            closing.close(world.dice.of(&blocks).ok_or("no block")?)?;
            let now = closing.given(session, &[&before.groups]).ok_or("nothing")?;
            let left_out = closing.read().layout_of(session, &now).left_out;
            if rearrange(&mut closing, session, &mut world.dice).is_none() {
                continue;
            }
            let Some(is) = closing.given(session, &[&now, &before.groups]) else {
                assert!(!left_out.is_empty(), "seed {seed}: nothing was given");
                without += 1;
                continue;
            };
            given += 1;
            let layout = closing.read().layout_of(session, &is);
            let said = |tabs: Vec<Tab>| -> Vec<_> {
                let said = |tab: Tab| (tab.key, tab.name, tab.locked, tab.layout);
                tabs.into_iter().map(said).collect()
            };
            debug(
                "rearranged",
                &said(layout.tabs),
                &said(closing.drawn(session)),
            )?;
            let slots = is.iter().flat_map(|group| group.tree.leaves());
            let has: Vec<_> = slots
                .flat_map(EntryRef::slot_entries)
                .map(|e| e.entry)
                .collect();
            let lost: Vec<_> = left_out
                .iter()
                .filter(|entry| !has.contains(entry))
                .collect();
            assert!(lost.is_empty(), "seed {seed}: lost {lost:?}");
            let had = ratios(&before.groups);
            for ratio in ratios(&is) {
                let same = had.iter().any(|was| was.to_bits() == ratio.to_bits());
                let near = had.iter().any(|was| share(*was) == share(ratio));
                assert!(same || !near, "seed {seed}: {ratio} is not in {had:?}");
            }
        }
    }
    assert!(given > 40 && without > 0, "{given} {without}");
    Ok(())
}
