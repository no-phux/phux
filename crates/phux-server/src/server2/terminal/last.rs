//! The directory a terminal was last in, for its next run.
//!
//! Core forgets it when the program exited by itself: whoever ran it was done.
//! The next run then starts where the first one did. After a signal, a crash or
//! a restart of the server it goes on where it was.

use std::path::PathBuf;
use std::time::Duration;

use phux_core::block::Opaque;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

/// How [`Saved`] is written.
const FORMAT: &str = "terminal.saved/1";

/// How often it is written at most. Every terminal shares one pace of
/// writing, and a program can change its directory as often as it likes.
const EVERY: Duration = Duration::from_secs(1);

/// What one run leaves the next.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    directory: Option<String>,
}

/// The directory an earlier run was last in, while it still is one.
pub(super) fn directory(saved: Option<&Opaque>) -> Option<PathBuf> {
    read(saved?).map(PathBuf::from).filter(|path| path.is_dir())
}

fn read(saved: &Opaque) -> Option<String> {
    if *saved.format != *FORMAT {
        tracing::warn!(format = %saved.format, "what a terminal saved is of another kind");
        return None;
    }
    match serde_json::from_slice::<Saved>(&saved.bytes) {
        Ok(saved) => saved.directory,
        Err(why) => {
            tracing::warn!(%why, "what a terminal saved can't be read");
            None
        }
    }
}

/// Where one run is, and what of that is written.
#[derive(Debug, Clone, Default)]
pub(super) struct Last {
    now: Option<String>,
    written: Option<String>,
    at: Option<Instant>,
}

impl Last {
    /// A run that starts with this.
    pub(super) fn of(saved: Option<&Opaque>) -> Self {
        let written = saved.and_then(read);
        Self {
            now: written.clone(),
            written,
            at: None,
        }
    }

    /// A run that goes on, which was there last.
    pub(super) fn goes_on(saved: Option<&Opaque>, now: Option<String>) -> Self {
        Self {
            now,
            ..Self::of(saved)
        }
    }

    pub(super) fn directory(&self) -> Option<String> {
        self.now.clone()
    }

    pub(super) fn moved(&mut self, to: String) {
        self.now = Some(to);
    }

    /// When it is to be written, if it is not yet.
    pub(super) fn due(&self) -> Option<Instant> {
        let owed = self.now != self.written;
        owed.then(|| self.at.map_or_else(Instant::now, |at| at + EVERY))
    }

    /// What is to be written now, if it is not yet.
    pub(super) fn write(&mut self) -> Option<Opaque> {
        self.due()?;
        let saved = Saved {
            directory: self.now.clone(),
        };
        self.written.clone_from(&self.now);
        self.at = Some(Instant::now());
        let bytes = serde_json::to_vec(&saved).ok()?;
        Some(Opaque {
            format: FORMAT.into(),
            bytes: bytes.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use phux_core::block::Opaque;
    use tokio::time::Instant;

    use super::{EVERY, FORMAT, Last, directory};

    #[test]
    fn the_next_run_starts_where_the_last_one_was() {
        let mut last = Last::default();
        assert_eq!(last.due(), None);
        last.moved("/".to_owned());
        let saved = last.write();
        assert_eq!(directory(saved.as_ref()), Some("/".into()));
        assert_eq!(last.write(), None, "it is written");

        let mut next = Last::of(saved.as_ref());
        next.moved("/".to_owned());
        assert_eq!(next.due(), None, "it is there already");
        next.moved("/not/there".to_owned());
        assert_eq!(directory(next.write().as_ref()), None);
    }

    #[test]
    fn it_is_not_written_all_the_time() {
        let mut last = Last::default();
        last.moved("/".to_owned());
        assert!(last.due().is_some_and(|due| due <= Instant::now()));
        let before = Instant::now();
        last.write();
        last.moved("/tmp".to_owned());
        last.moved("/usr".to_owned());
        assert!(last.due().is_some_and(|due| due >= before + EVERY));
        assert_eq!(directory(last.write().as_ref()), Some("/usr".into()));
    }

    #[test]
    fn what_is_not_its_own_is_nothing() {
        let of = |format: &str, bytes: &'static str| Opaque {
            format: format.into(),
            bytes: bytes.into(),
        };
        assert_eq!(directory(None), None);
        let other = of("acme.app/1", "{\"directory\":\"/\"}");
        assert_eq!(directory(Some(&other)), None);
        assert_eq!(directory(Some(&of(FORMAT, "{"))), None);
        // A later one may know more.
        let more = of(FORMAT, "{\"directory\":\"/\",\"more\":1}");
        assert_eq!(directory(Some(&more)), Some("/".into()));
    }
}
