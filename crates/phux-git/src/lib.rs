//! The server's checkout methods over the user's own `git` and `gh`: the
//! bounded [`checkout`] surface on the checkout a Terminal is in. Hooks,
//! config, credentials and ignore rules behave as they do in the terminal.
//! Calls block; callers run them off their async runtime.

#[cfg(unix)]
mod bounded;
#[cfg(unix)]
pub mod checkout;
mod head;
#[cfg(unix)]
mod status;
#[cfg(all(test, unix))]
mod tests;

pub use head::head;

/// Where a change sits relative to the index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Area {
    /// Unmerged: both sides changed it.
    Conflicted,
    /// In the index, ready to commit.
    Staged,
    /// Tracked and changed in the working tree.
    Unstaged,
    /// Not tracked yet.
    Untracked,
}
