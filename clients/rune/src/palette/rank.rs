//! Ranking the palette's rows against what was typed, with the matcher
//! every phux palette shares.

use phux_design::palette::{Fields, Hit as Match, Query, tight_only};

use super::{Hit, Item, Target};
use crate::keys::Shortcut;

/// `query` against `text` with the matcher every phux palette shares
/// ([`phux_design::palette`]): every word must match, in any order, as
/// fragments or initials, and the matched characters are placed where they
/// read best (word starts, runs). `None` when some word does not match.
pub(super) fn score(query: &Query, text: &str) -> Option<Match> {
    let fields = Fields {
        title: text,
        ..Fields::default()
    };
    phux_design::palette::score(query, &fields)
}

/// How well `item` matches `query`: its title (lit), else, for less, its
/// detail (the session, or an action's keys).
fn scored(item: &Item, query: &Query, words: &[&str]) -> Option<Match> {
    // Tab numbers are resolved exactly by the finder. Never fuzzy-match
    // the common ‘Tab’ detail or generic terminal type on every row.
    if matches!(item.target, Target::Tab { .. }) {
        return score(query, &item.title);
    }
    // Only explicit type words: a fuzzy "tm" must not match every terminal.
    let aliases: &[&str] = match &item.target {
        Target::Terminal { .. } => words
            .iter()
            .find(|word| word.eq_ignore_ascii_case(item.kind))
            .map_or(&[][..], std::slice::from_ref),
        // Keep aliases separate so fuzzy matches cannot span unrelated names.
        Target::Action(Shortcut::ReopenClosedTab) => {
            &["reopen closed tab", "reopen pane", "reopen session"]
        }
        Target::Action(Shortcut::LastPane) => &["back", "go back", "previous pane"],
        Target::Action(Shortcut::JumpToAttention) => &["unread", "next unread"],
        Target::Action(Shortcut::CloseTerminal) => &["kill pane", "kill terminal", "close pane"],
        Target::Action(Shortcut::CloseTab) => &["kill tab"],
        _ => &[],
    };
    let fields = Fields {
        title: &item.title,
        aliases,
        // A launch folder describes where New will run, not a name for New.
        detail: (item.kind != "create").then_some(item.detail.as_str()),
    };
    phux_design::palette::score(query, &fields)
}

/// The items matching `query`, best first. An empty query keeps list order.
///
/// The ranking is kept for the same items and query: the open palette's
/// view, a key and its preview each rank the one list, and a streaming
/// terminal builds the view every frame ([`crate::perf::PALETTE_RANKS`]
/// counts the rankings run).
pub(crate) fn rank(items: Vec<Item>, query: &str) -> Vec<Hit> {
    type Ranked = (Vec<Item>, String, Vec<Hit>);
    const KEEP: usize = 4;
    thread_local! {
        static RANKED: std::cell::RefCell<Vec<Ranked>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }
    RANKED.with_borrow_mut(|ranked| {
        let same = |(i, q, _): &Ranked| *i == items && q == query;
        if let Some(at) = ranked.iter().position(same) {
            let kept = ranked.remove(at);
            let hits = kept.2.clone();
            ranked.insert(0, kept);
            return hits;
        }
        crate::perf::PALETTE_RANKS.incr();
        let hits = ranked_now(&items, query);
        ranked.insert(0, (items, query.to_owned(), hits.clone()));
        ranked.truncate(KEEP);
        hits
    })
}

fn ranked_now(items: &[Item], query: &str) -> Vec<Hit> {
    let words: Vec<_> = query.split_whitespace().collect();
    let query = Query::parse(query);
    let mut found: Vec<(&Item, Match)> = items
        .iter()
        .filter_map(|item| Some((item, scored(item, &query, &words)?)))
        .collect();
    // Letters scattered inside words only answer when nothing better does.
    tight_only(&mut found, |(_, found)| found.loose);
    let mut hits: Vec<Hit> = found
        .into_iter()
        .map(|(item, found)| Hit {
            item: item.clone(),
            score: found.score,
            matched: found.title_positions,
        })
        .collect();
    if !query.is_empty() {
        hits.sort_by_key(|hit| std::cmp::Reverse(hit.score));
    }
    hits
}
