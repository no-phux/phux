//! `phux ls SESSION`: one session's summary, then its panes, exceptions
//! first.

use crate::human::printable;

/// `dir` with the home directory spelled `~`.
pub(crate) fn home_relative(dir: &str) -> String {
    let dir = printable(dir);
    let home = std::env::var("HOME").unwrap_or_default();
    if home.is_empty() {
        return dir;
    }
    if dir == home {
        return "~".to_owned();
    }
    match dir.strip_prefix(&home) {
        Some(rest) if rest.starts_with('/') => format!("~{rest}"),
        _ => dir,
    }
}
