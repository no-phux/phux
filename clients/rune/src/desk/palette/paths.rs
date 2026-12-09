//! Host path search and request correlation in the palette.
//!
//! A new query keeps the rows the last answer gave, and the pick on them,
//! until the host answers it: the list never empties under each key, so
//! the panel never bounces. "Searching…" is said only where there is
//! nothing to show and the host has been quiet past [`SHOW_AFTER`].

use phux_client_runtime::Client;
use phux_client_runtime::control::{PathAnswer, PathMatchKind, PathSearchStatus};
use phux_protocol::ids::ResourceId;
use rune::Tx;

use super::{Desk, Mode, NoticeKind};

/// How long a search with nothing to show waits before saying it is
/// searching: an answer inside it lands without the note flashing first.
pub(crate) const SHOW_AFTER: f64 = 0.2;

/// A path search on the focused pane's host.
#[derive(Debug, Clone, PartialEq)]
pub struct PathSearch {
    /// The pane a picked path goes to.
    pub terminal: ResourceId,
    /// Its folder: the search's root, and what paths read relative to.
    pub origin: String,
    /// The request whose answer counts; later ones replace it.
    pub(super) pending: u32,
    /// The clock when a poll first saw `pending` unanswered.
    asked: Option<f64>,
    /// Whether `pending` has been unanswered past [`SHOW_AFTER`].
    slow: bool,
    /// Absolute paths in the server's order, and whether each is a folder:
    /// the last answer's, kept while a newer query is pending.
    pub rows: Vec<(String, bool)>,
    /// Why there is nothing to show, or what the answer left out.
    pub note: Option<String>,
}

impl PathSearch {
    pub const fn searching(&self) -> bool {
        self.pending != 0
    }

    /// Whether the list says "Searching…": nothing to show, and the host
    /// quiet past [`SHOW_AFTER`].
    pub const fn says_searching(&self) -> bool {
        self.searching() && self.slow && self.rows.is_empty()
    }
}

impl Desk {
    /// Paths under the focused pane's folder, searched on its host.
    pub(in crate::desk) fn open_paths(&mut self) {
        let Some(terminal) = self.shown_resource().cloned() else {
            return;
        };
        let Some(origin) = self.focused_cwd() else {
            return self.say(
                NoticeKind::Error,
                "This pane hasn't said which folder it is in.",
            );
        };
        self.open_palette(Mode::Paths);
        self.connection.paths = Some(PathSearch {
            terminal,
            origin,
            pending: 0,
            asked: None,
            slow: false,
            rows: Vec::new(),
            note: None,
        });
        self.search_paths();
    }

    /// Ask the host for the paths the query names; an empty query lists the
    /// folder itself. The rows on screen stay until the answer replaces them.
    pub(super) fn search_paths(&mut self) {
        let (Some(client), Some(search)) =
            (&self.connection.client, self.connection.paths.as_mut())
        else {
            return;
        };
        let query = self.palette_query.text.trim().to_owned();
        let host = search.terminal.host().cloned();
        let recursive = !query.is_empty();
        search.pending = client.with_control(|control| {
            control.path_query(search.origin.clone(), query, recursive, host)
        });
        // The wait starts again with each query, stamped by the next poll.
        search.asked = None;
        search.slow = false;
        if search.pending == 0 {
            search.rows.clear();
            search.note = Some("Path search is unavailable on this server.".to_owned());
        }
    }

    /// Answers to the path search, and its wait. True when the list
    /// changed.
    pub(in crate::desk) fn take_paths(&mut self, client: &Client, tx: &mut Tx) -> bool {
        let answers =
            client.with_control(phux_client_runtime::control::ControlPlane::take_path_answers);
        let mut builtin = None;
        let mut changed = false;
        for answer in answers {
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            if self.plugin_path_answer(client, &answer) {
                changed = true;
                continue;
            }
            if self
                .connection
                .paths
                .as_ref()
                .is_some_and(|search| search.pending == answer.request_id)
            {
                builtin = Some(answer);
            }
        }
        if let Some(answer) = builtin {
            self.install_path_answer(answer);
            changed = true;
        }
        changed | self.wait_for_paths(tx)
    }

    /// Stamp a pending search's wait and wake when it runs out. True when
    /// it just ran out, so the list can say it is searching.
    fn wait_for_paths(&mut self, tx: &mut Tx) -> bool {
        let clock = self.clock;
        let Some(search) = self.connection.paths.as_mut().filter(|s| s.searching()) else {
            return false;
        };
        let asked = *search.asked.get_or_insert(clock);
        let due = asked + SHOW_AFTER;
        if clock < due {
            tx.wake_at(due);
            return false;
        }
        !std::mem::replace(&mut search.slow, true)
    }

    fn install_path_answer(&mut self, answer: PathAnswer) {
        let Some(search) = self.connection.paths.as_mut() else {
            return;
        };
        search.pending = 0;
        search.asked = None;
        search.slow = false;
        search.rows = answer
            .rows
            .iter()
            .map(|row| (row.path.clone(), row.kind == PathMatchKind::Directory))
            .collect();
        search.note = match (answer.failure, answer.status) {
            (Some(_), _) if !answer.message.is_empty() => Some(answer.message),
            (Some(_), _) => Some("The host couldn't search here.".to_owned()),
            (None, Some(PathSearchStatus::Truncated)) => {
                Some("More match; keep typing to narrow them.".to_owned())
            }
            (None, Some(PathSearchStatus::Warming)) => {
                Some("The host is still indexing; try again shortly.".to_owned())
            }
            _ => None,
        };
        self.palette_picked = 0;
    }
}

#[cfg(test)]
mod tests;
