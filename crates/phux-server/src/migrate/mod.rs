//! 1.x records made into the first records of a 2.0 store.
//!
//! ```text
//! a copy of a 1.x store ─ Old::read ─┐
//!                                    ├─▶ convert ─▶ Seed for Store::create, and a Report
//! a live server's records ─ Old::of ─┘
//! ```
//!
//! Nothing here writes a file, asks for the time or rolls a die, so the store
//! and a live handoff, converted apart, agree. What a 1.x record means is said
//! once, by the reader the running server uses too (`legacy1`).
//! [`convert`] adds what that has no use for: the pane numbers people know,
//! who opened what, how to start it, and the ids agents know themselves by.
//! Everything that could not stay as it was is in the [`Report`].

mod convert;
mod external;
mod old;
mod report;
#[cfg(test)]
mod tests;

pub use convert::{Converted, LAUNCH, ROW, Standing, convert};
pub use external::conversation_id;
pub use old::Old;
pub use report::{Counts, Note, Report};

/// Why nothing was converted.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The copy could not be read.
    #[error("the 1.x store could not be read: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// It is not a store this build knows how to read.
    #[error("the file has schema {0}, and only a 1.x store of schema 1 can be converted")]
    Schema(i64),
    /// There is a file, and no server ever wrote its records to it.
    #[error("the 1.x store holds nothing")]
    Empty,
    /// A record is damaged. A 1.x server refuses the store for it too.
    #[error("{table} {key} in the 1.x store can't be read: {why}")]
    Record {
        /// Its table.
        table: &'static str,
        /// Its key in hex, or the name of a value.
        key: String,
        /// What is wrong with it.
        why: String,
    },
    /// The records contradict each other. A 1.x server refuses them too.
    #[error("the 1.x records don't fit together: {0}")]
    Broken(String),
    /// What came of them breaks a 2.0 rule: a fault in the converter.
    #[error("the converted records break these rules: {0}")]
    Rules(String),
}
