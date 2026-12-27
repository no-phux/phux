//! Ranking the palette's rows against what was typed, with the matcher
//! every phux palette shares, and grouping terminals under their tabs.

use phux_design::palette::{Fields, Hit as Match, Query, tight_only};
use phux_protocol::ids::ResourceId;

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
        Target::Setting(title) => crate::ui::setting_aliases(title),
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
pub(crate) fn rank(items: Vec<Item>, query: &str) -> Vec<Hit> {
    rank_grouped(items, &[], query)
}

/// A tab's terminals, which the palette lists under the tab's title.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TabGroup {
    pub title: String,
    pub session: String,
    pub panes: Vec<ResourceId>,
}

/// [`rank`], with each terminal of `tabs` under a heading for its tab,
/// placed where its best terminal ranks. A tab whose title matches brings
/// all its terminals, and a matched terminal brings its tab's heading.
///
/// The ranking is kept for the same items, tabs and query: the open
/// palette's view, a key and its preview each rank the one list, and a
/// streaming terminal builds the view every frame
/// ([`crate::perf::PALETTE_RANKS`] counts the rankings run).
pub(crate) fn rank_grouped(items: Vec<Item>, tabs: &[TabGroup], query: &str) -> Vec<Hit> {
    type Ranked = (Vec<Item>, Vec<TabGroup>, String, Vec<Hit>);
    const KEEP: usize = 4;
    thread_local! {
        static RANKED: std::cell::RefCell<Vec<Ranked>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }
    RANKED.with_borrow_mut(|ranked| {
        let same = |(i, t, q, _): &Ranked| *i == items && t == tabs && q == query;
        if let Some(at) = ranked.iter().position(same) {
            let kept = ranked.remove(at);
            let hits = kept.3.clone();
            ranked.insert(0, kept);
            return hits;
        }
        crate::perf::PALETTE_RANKS.incr();
        let hits = ranked_now(&items, tabs, query);
        ranked.insert(0, (items, tabs.to_vec(), query.to_owned(), hits.clone()));
        ranked.truncate(KEEP);
        hits
    })
}

fn tab_of(item: &Item, tabs: &[TabGroup]) -> Option<usize> {
    match &item.target {
        Target::Terminal { id, .. } if item.kind == "terminal" => {
            tabs.iter().position(|tab| tab.panes.contains(id))
        }
        _ => None,
    }
}

fn ranked_now(items: &[Item], tabs: &[TabGroup], query: &str) -> Vec<Hit> {
    let words: Vec<_> = query.split_whitespace().collect();
    let query = Query::parse(query);
    let mut titled: Vec<_> = tabs.iter().map(|tab| score(&query, &tab.title)).collect();
    // A terminal whose tab's title matched comes with it, just below.
    let by_tab = |item: &Item| {
        let tab = titled[tab_of(item, tabs)?].as_ref()?;
        Some(Match {
            score: tab.score - 1,
            title_positions: Vec::new(),
            loose: tab.loose,
        })
    };
    let mut found: Vec<(&Item, Match)> = items
        .iter()
        .filter_map(|item| Some((item, scored(item, &query, &words).or_else(|| by_tab(item))?)))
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
    if tabs.is_empty() {
        return hits;
    }
    // The first pane fixes its tab's position. Later panes join it in rank order.
    let mut positions = vec![None; tabs.len()];
    let mut rows = Vec::with_capacity(hits.len());
    for mut hit in hits {
        let Some(tab) = tab_of(&hit.item, tabs) else {
            rows.push((hit, Vec::new()));
            continue;
        };
        let at = positions[tab].get_or_insert_with(|| {
            let matched = titled[tab].take().map_or_default(|tab| tab.title_positions);
            rows.push((tabs[tab].heading(matched), Vec::new()));
            rows.len() - 1
        });
        hit.item.kind = "pane";
        rows[*at].1.push(hit);
    }
    rows.into_iter()
        .flat_map(|(row, panes)| std::iter::once(row).chain(panes))
        .collect()
}

impl TabGroup {
    fn heading(&self, matched: Vec<usize>) -> Hit {
        Hit {
            item: Item {
                title: self.title.clone(),
                detail: self.session.clone(),
                kind: "tab",
                target: Target::Terminal {
                    id: self.panes[0].clone(),
                    session: self.session.clone(),
                },
            },
            score: 0,
            matched,
        }
    }
}
