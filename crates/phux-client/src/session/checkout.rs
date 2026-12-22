use std::path::Path;

use phux_core::project_identity::attr;
use phux_protocol::wire::info::SessionInfo;

/// The session attribute naming the directory a session was made for.
pub const DIRECTORY: &str = "directory";

/// Whether two paths name one place, through any symlink.
#[must_use]
pub fn same_place(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// The checkout a session's attributes say it was made in: its repository
/// identity's, else its working directory.
#[must_use]
pub fn recorded_checkout(attrs: &[(String, String)]) -> Option<&str> {
    let value = |wanted: &str| {
        let pair = attrs.iter().find(|(name, _)| name == wanted);
        pair.map(|(_, value)| value.as_str())
    };
    value(attr::CHECKOUT).or_else(|| value(DIRECTORY))
}

/// The sessions made in the checkout at `root`, whatever they are called
/// now. One that recorded no checkout is never among them: its name says
/// nothing about where it runs.
#[must_use]
pub fn sessions_at_checkout<'a>(sessions: &'a [SessionInfo], root: &Path) -> Vec<&'a SessionInfo> {
    let is_root = |recorded: &str| same_place(Path::new(recorded), root);
    sessions
        .iter()
        .filter(|session| recorded_checkout(&session.attrs).is_some_and(is_root))
        .collect()
}
