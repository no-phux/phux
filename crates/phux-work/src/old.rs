//! The tasks that phux 1.x kept in this store. They are only read: what they
//! are in is never changed and never deleted.

use std::path::Path;

use crate::error::Error;
use crate::snapshot::open_read_only;

/// One task of phux 1.x.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OldTask {
    /// Its name there, such as `github.com/acme/web/3`.
    pub alias: String,
    /// The repository it was for.
    pub repo: String,
    /// One line.
    pub title: String,
    /// What was to be done. Empty when nothing was said.
    pub description: String,
    /// How it stood, in the word that was kept.
    pub state: String,
    /// It was taken off the list.
    pub archived: bool,
    /// RFC 3339 time of its last change.
    pub updated_at: String,
}

/// All tasks in the store at `path`, oldest first. None when there is no store.
///
/// # Errors
///
/// [`Error::Sqlite`] when the file can't be read.
pub fn old_tasks(path: &Path) -> Result<Vec<OldTask>, Error> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let conn = open_read_only(path)?;
    let mut rows = conn.prepare(
        "SELECT display_alias, repo, title, description, state, archived, updated_at
         FROM objective ORDER BY created_at, repo, alias_number",
    )?;
    let tasks = rows.query_map([], |row| {
        Ok(OldTask {
            alias: row.get(0)?,
            repo: row.get(1)?,
            title: row.get(2)?,
            description: row.get(3)?,
            state: row.get(4)?,
            archived: row.get(5)?,
            updated_at: row.get(6)?,
        })
    })?;
    Ok(tasks.collect::<Result<_, _>>()?)
}
