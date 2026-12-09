//! The session switcher's order: the sessions this window was last in,
//! most recent first, with the one you are in last, so Return on the first
//! row goes back to where you just were, as ⌘Tab does.

use std::cell::RefCell;

use super::super::{Hit, Target};

/// How many sessions the window remembers having been in.
const KEEP: usize = 16;

thread_local! {
    /// The sessions this window was in, most recent first: one window per
    /// process thread, as the palette's ranking cache is kept.
    static VISITED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// `session` is where the window is now: it moves to the front.
pub(crate) fn visited(session: &str) {
    VISITED.with_borrow_mut(|seen| {
        if seen.first().is_some_and(|first| first == session) {
            return;
        }
        seen.retain(|name| name != session);
        seen.insert(0, session.to_owned());
        seen.truncate(KEEP);
    });
}

/// Where `session` falls in the window's own memory: `None` when it was
/// never visited here.
fn recency(session: &str) -> Option<usize> {
    VISITED.with_borrow(|seen| seen.iter().position(|name| name == session))
}

/// The session picker's empty-query `hits` most recently used first: the
/// sessions this window was in, then the server's own recency (`touched`,
/// higher is newer), then the stored order; the session you are in
/// (`current`) last. What typing would create keeps its place after them.
/// A linked worktree's `└` reads only under its project, so it drops here.
pub(crate) fn recent_first(
    hits: Vec<Hit>,
    current: Option<&str>,
    touched: impl Fn(&str) -> Option<u64>,
) -> Vec<Hit> {
    let (mut sessions, rest): (Vec<Hit>, Vec<Hit>) = hits
        .into_iter()
        .partition(|hit| matches!(hit.item.target, Target::Session(_)));
    let name = |hit: &Hit| match &hit.item.target {
        Target::Session(name) => name.clone(),
        _ => String::new(),
    };
    // Stable, so sessions alike in every key keep the stored order.
    sessions.sort_by_key(|hit| {
        let name = name(hit);
        let here = current == Some(name.as_str());
        (
            here,
            recency(&name).unwrap_or(usize::MAX),
            std::cmp::Reverse(touched(&name)),
        )
    });
    for hit in &mut sessions {
        if let Some(bare) = hit.item.title.strip_prefix("└ ") {
            hit.item.title = bare.to_owned();
            // The prefix's characters no longer lead the title.
            let skip = "└ ".chars().count();
            hit.matched = hit
                .matched
                .iter()
                .filter_map(|&at| at.checked_sub(skip))
                .collect();
        }
    }
    sessions.extend(rest);
    sessions
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::Item;

    fn session(name: &str) -> Hit {
        Hit {
            item: Item {
                title: name.to_owned(),
                detail: String::new(),
                kind: "session",
                target: Target::Session(name.trim_start_matches("└ ").to_owned()),
            },
            score: 0,
            matched: Vec::new(),
        }
    }

    fn names(hits: &[Hit]) -> Vec<&str> {
        hits.iter().map(|h| h.item.title.as_str()).collect()
    }

    #[test]
    fn the_last_session_leads_and_the_current_one_comes_last() {
        visited("work");
        visited("docs");
        let hits = ["docs", "notes", "work", "play"].map(session).to_vec();
        let ordered = recent_first(hits, Some("docs"), |_| None);
        assert_eq!(names(&ordered), ["work", "notes", "play", "docs"]);
    }

    #[test]
    fn the_server_recency_orders_sessions_this_window_never_visited() {
        let hits = ["a", "b", "c"].map(session).to_vec();
        let touched = |name: &str| match name {
            "c" => Some(9),
            "a" => Some(3),
            _ => None,
        };
        let ordered = recent_first(hits, Some("b"), touched);
        assert_eq!(names(&ordered), ["c", "a", "b"]);
    }

    #[test]
    fn a_worktree_drops_its_branch_mark_out_of_its_project_and_creation_stays_last() {
        let mut hits = vec![session("main"), session("└ topic")];
        hits.push(Hit {
            item: Item {
                title: "New session".to_owned(),
                detail: String::new(),
                kind: "action",
                target: Target::NewSession("x".to_owned()),
            },
            score: 0,
            matched: Vec::new(),
        });
        let ordered = recent_first(hits, Some("main"), |_| None);
        assert_eq!(names(&ordered), ["topic", "main", "New session"]);
    }
}
