//! The session switcher's order: the sessions this window was last in,
//! most recent first, with the one you are in last, so Return on the first
//! row goes back to where you just were, as ⌘Tab does.

use super::super::{Hit, Target};

/// How many sessions a window remembers having been in, per machine.
const KEEP: usize = 16;

/// The sessions one window was in, most recent first, each with the
/// machine (its server's HELLO identity) it is on: a name on one machine is
/// no visit to the same name on another.
#[derive(Debug, Default)]
pub(crate) struct Visited(Vec<(Vec<u8>, String)>);

impl Visited {
    /// The window is in `session` on `server`: it moves to the front.
    pub(crate) fn note(&mut self, server: &[u8], session: &str) {
        let here = |(on, name): &(Vec<u8>, String)| on == server && name == session;
        let mine = self.0.iter().find(|(on, _)| on == server);
        if mine.is_some_and(here) {
            return;
        }
        self.0.retain(|entry| !here(entry));
        self.0.insert(0, (server.to_vec(), session.to_owned()));
        let mut kept = 0;
        self.0.retain(|(on, _)| {
            kept += usize::from(on == server);
            on != server || kept <= KEEP
        });
    }

    /// This machine's visits only, newest first.
    pub(crate) fn recent<'a>(&'a self, server: &'a [u8]) -> impl Iterator<Item = &'a str> {
        self.0
            .iter()
            .filter(move |(on, _)| on == server)
            .map(|(_, name)| name.as_str())
    }

    /// Where `session` on `server` falls in the window's memory, newest
    /// first: `None` when the window was never in it.
    pub(crate) fn rank(&self, server: &[u8], session: &str) -> Option<usize> {
        self.recent(server).position(|name| name == session)
    }
}

/// The session picker's empty-query `hits` most recently used first: the
/// sessions this window was in (`visited`, lower is newer), then the
/// server's own recency (`touched`, higher is newer), then the stored order;
/// the session you are in (`current`) last. What typing would create keeps
/// its place after them.
/// A linked worktree's `└` reads only under its project, so it drops here.
pub(crate) fn recent_first(
    hits: Vec<Hit>,
    current: Option<&str>,
    visited: impl Fn(&str) -> Option<usize>,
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
            visited(&name).unwrap_or(usize::MAX),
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
        let mut seen = Visited::default();
        seen.note(b"m", "work");
        seen.note(b"m", "docs");
        let hits = ["docs", "notes", "work", "play"].map(session).to_vec();
        let ordered = recent_first(hits, Some("docs"), |n| seen.rank(b"m", n), |_| None);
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
        let ordered = recent_first(hits, Some("b"), |_| None, touched);
        assert_eq!(names(&ordered), ["c", "a", "b"]);
    }

    #[test]
    fn each_machine_keeps_its_own_visits() {
        let mut seen = Visited::default();
        seen.note(b"m", "work");
        seen.note(b"n", "work");
        seen.note(b"n", "play");
        seen.note(b"m", "docs");
        assert_eq!(seen.rank(b"m", "work"), Some(1));
        assert_eq!(seen.rank(b"n", "work"), Some(1));
        assert_eq!(seen.rank(b"n", "docs"), None);
        for at in 0..2 * KEEP {
            seen.note(b"m", &at.to_string());
        }
        assert_eq!(
            seen.rank(b"n", "work"),
            Some(1),
            "another's never pushed out"
        );
        assert_eq!(seen.rank(b"m", "docs"), None);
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
        let ordered = recent_first(hits, Some("main"), |_| None, |_| None);
        assert_eq!(names(&ordered), ["topic", "main", "New session"]);
    }
}
