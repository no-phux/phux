//! Every block of a session, and every question, as lists.

use std::collections::BTreeSet;

use phux_core::block::{BlockKey, TabKey};

use super::ask::Ask;
use super::view::SessionView;

/// One block in a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts, each its own mark in a list"
)]
pub struct Row {
    /// The block.
    pub block: BlockKey,
    /// The tab it is in. Absent: it is in none, which leaves it no less a
    /// row of its own.
    pub tab: Option<TabKey>,
    /// Whether it is behind another in its spot, for a client that has not
    /// chosen what is in front.
    pub behind: bool,
    /// The block in a tab whose spot it can be seen in, such as an agent's
    /// terminal. Only to draw them together; it may be absent.
    pub seen_in: Option<BlockKey>,
    /// Whether it waits for a person, or a part of it does
    /// ([`SessionView::whole_of`]). The part has a row as well, and does not
    /// say it once more.
    pub needs_you: bool,
    /// Whether it can be told things and can ask. A list of agents is the
    /// rows with this, whoever made them.
    pub converses: bool,
    /// Whether it finished what it was asked and this person has not looked
    /// since, on any device.
    pub finished_unseen: bool,
    /// The client it floats over ([`super::Port::client`]), if it is a popup.
    /// It is on screen there, so there is nothing to reopen.
    pub popup_of: Option<u32>,
}

/// Every block that is not closing: those in tabs, in the order of the tabs
/// and of the spots in them, then the others by their numbers.
///
/// Whatever made a block and whatever it runs in, it has a row here.
#[must_use]
pub fn rows(view: &SessionView) -> Vec<Row> {
    let finished = |key| view.live_of(key).is_some_and(super::Live::finished_unseen);
    let waiting = view.blocks().map(|block| block.key);
    let waiting = waiting.filter(|key| view.live_of(*key).is_some_and(super::Live::needs_you));
    let waiting: BTreeSet<_> = waiting.map(|key| view.whole_of(key)).collect();
    let needs_you = |key| waiting.contains(&key);
    let mut out = Vec::new();
    let mut listed = BTreeSet::new();
    for tab in view.tabs() {
        let drawn = view.drawn(tab.key);
        let stacks = drawn.iter().flat_map(|layout| layout.leaves());
        for (stack, block) in stacks.flat_map(|s| s.blocks().iter().map(move |b| (s, *b))) {
            if listed.insert(block) {
                out.push(Row {
                    block,
                    tab: Some(tab.key),
                    behind: stack.default_front() != block,
                    seen_in: None,
                    needs_you: needs_you(block),
                    finished_unseen: finished(block),
                    popup_of: None,
                    converses: view.block(block).is_some_and(|b| b.facts.converses),
                });
            }
        }
    }
    for block in view.detached() {
        if view.closing(block.key).is_none() {
            out.push(Row {
                block: block.key,
                tab: None,
                behind: false,
                seen_in: view.position(block.key).map(|(_, spot)| spot),
                needs_you: needs_you(block.key),
                finished_unseen: finished(block.key),
                popup_of: view.popup_of(block.key),
                converses: block.facts.converses,
            });
        }
    }
    out
}

/// One open question and who asks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Question<'a> {
    /// The block that asks. An answer goes to it, not to any terminal.
    pub block: BlockKey,
    /// The question.
    pub ask: &'a Ask,
}

/// Every open question of the session, in the order of [`rows`].
#[must_use]
pub fn questions(view: &SessionView) -> Vec<Question<'_>> {
    let rows = rows(view).into_iter();
    rows.flat_map(|row| {
        let asks = view.live_of(row.block).map_or(&[][..], |live| &live.asks);
        let block = row.block;
        asks.iter().map(move |ask| Question { block, ask })
    })
    .collect()
}
