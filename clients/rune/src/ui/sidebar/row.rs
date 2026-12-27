//! A sidebar row: one tab with inline members, or a resource no tab holds.

use super::super::Tokens;
use super::super::state_marks::face;

use crate::activity::Mark;

/// What a pane is doing, as every list of panes says it: its agent and its
/// mark's word, and whether a state word is in it (it takes the state's
/// tint). `None` when there is neither.
pub(in crate::ui) fn doing(agent: Option<&str>, mark: Mark, t: &Tokens) -> Option<(String, bool)> {
    let word = (mark != Mark::None).then(|| face(mark, t).word).flatten();
    match (agent, word) {
        (Some(agent), Some(word)) => Some((format!("{agent} · {word}"), true)),
        (None, Some(word)) => Some((word.to_owned(), true)),
        (Some(agent), None) => Some((agent.to_owned(), false)),
        (None, None) => None,
    }
}
