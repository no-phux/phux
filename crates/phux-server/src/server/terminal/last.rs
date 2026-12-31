//! What one run of a terminal leaves for the next: the directory it was last
//! in, and how what runs in it can go on.
//!
//! Core forgets it when the program exited by itself: whoever ran it was done.
//! The next run then starts as the first one did. After a signal, a crash or
//! a restart of the server it goes on where it was ([`super::again`]).

use std::path::PathBuf;
use std::time::Duration;

use phux_core::block::Opaque;
use phux_core::{ProgramResume, ProgramResumeUpdate, ResumeToken};
use phux_protocol::v2::terminal::Conversation;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use super::question::lost::Name;

/// How [`Saved`] is written.
const FORMAT: &str = "terminal.saved/1";

/// How often it is written at most. Every terminal shares one pace of
/// writing, and a program can change its directory as often as it likes.
const EVERY: Duration = Duration::from_secs(1);

/// What one run leaves the next.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Saved {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) directory: Option<String>,
    /// The one that an agent, or its hook, said it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) conversation: Option<Conversation>,
    /// What the program wants to be started with again (OSC 7577).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) program: Option<Box<ProgramResume>>,
    /// The same in the older way (OSC 7501).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) token: Option<ResumeToken>,
    /// The questions of `phux ask` there, the newest last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) asked: Vec<Name>,
}

impl Saved {
    /// What an earlier run left, or nothing.
    pub(super) fn of(saved: Option<&Opaque>) -> Self {
        let Some(saved) = saved else {
            return Self::default();
        };
        if *saved.format != *FORMAT {
            tracing::warn!(format = %saved.format, "what a terminal saved is of another kind");
            return Self::default();
        }
        serde_json::from_slice(&saved.bytes).unwrap_or_else(|why| {
            tracing::warn!(%why, "what a terminal saved can't be read");
            Self::default()
        })
    }

    /// The directory, while it still is one.
    pub(super) fn directory(&self) -> Option<PathBuf> {
        let path = self.directory.as_ref().map(PathBuf::from);
        path.filter(|path| path.is_dir())
    }
}

/// What one run would leave now, and what of that is written.
#[derive(Debug, Clone, Default)]
pub(super) struct Last {
    now: Saved,
    written: Saved,
    at: Option<Instant>,
}

impl Last {
    /// A run that starts with this. What the program before wanted is spent,
    /// and this one says it anew. Its conversation is only known from there
    /// until it does.
    pub(super) fn of(written: Saved) -> Self {
        // That one was open is told once.
        let asked = written.asked.iter().cloned();
        let asked = asked.map(|name| Name {
            is_open: false,
            ..name
        });
        let now = Saved {
            program: None,
            token: None,
            asked: asked.collect(),
            ..written.clone()
        };
        Self {
            now,
            written,
            at: None,
        }
    }

    /// A run that goes on, which had this last.
    pub(super) const fn goes_on(written: Saved, now: Saved) -> Self {
        Self {
            now,
            written,
            at: None,
        }
    }

    pub(super) const fn now(&self) -> &Saved {
        &self.now
    }

    pub(super) fn moved(&mut self, to: String) {
        self.now.directory = Some(to);
    }

    pub(super) fn asks(&mut self, token: Option<ResumeToken>) {
        self.now.token = token;
    }

    pub(super) fn asked(&mut self, names: Vec<Name>) {
        self.now.asked = names;
    }

    /// The program says how to start it again, or that it is not to be.
    pub(super) fn wants(&mut self, update: ProgramResumeUpdate) {
        let had = &mut self.now.program;
        match update {
            ProgramResumeUpdate::Put(record) => {
                let is_older =
                    |had: &ProgramResume| had.pid == record.pid && record.time < had.time;
                if !had.as_deref().is_some_and(is_older) {
                    *had = Some(Box::new(record));
                }
            }
            ProgramResumeUpdate::Clear { pid } => {
                had.take_if(|had| had.pid == pid);
            }
        }
    }

    pub(super) fn talks(&mut self, said: Conversation) {
        let had = &mut self.now.conversation;
        if said.closed {
            had.take_if(|had| (&had.provider, &had.native_id) == (&said.provider, &said.native_id));
        } else {
            *had = Some(said);
        }
    }

    /// When it is to be written, if it is not yet.
    pub(super) fn due(&self) -> Option<Instant> {
        let owed = self.now != self.written;
        owed.then(|| self.at.map_or_else(Instant::now, |at| at + EVERY))
    }

    /// What is to be written now, if it is not yet.
    pub(super) fn write(&mut self) -> Option<Opaque> {
        self.due()?;
        self.written.clone_from(&self.now);
        self.at = Some(Instant::now());
        let bytes = serde_json::to_vec(&self.now).ok()?;
        Some(Opaque {
            format: FORMAT.into(),
            bytes: bytes.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use phux_core::block::Opaque;
    use phux_core::{ProgramResume, ProgramResumeUpdate, ResumeToken};
    use phux_protocol::v2::terminal::Conversation;
    use tokio::time::Instant;

    use super::{EVERY, FORMAT, Last, Saved};

    fn directory(saved: Option<&Opaque>) -> Option<std::path::PathBuf> {
        Saved::of(saved).directory()
    }

    #[test]
    fn the_next_run_starts_where_the_last_one_was() {
        let mut last = Last::default();
        assert_eq!(last.due(), None);
        last.moved("/".to_owned());
        let saved = last.write();
        assert_eq!(directory(saved.as_ref()), Some("/".into()));
        assert_eq!(last.write(), None, "it is written");

        let mut next = Last::of(Saved::of(saved.as_ref()));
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

    #[test]
    fn what_a_program_wants_is_spent_by_the_next_run() {
        let mut last = Last::default();
        last.asks(ResumeToken::new("nvim", "a1"));
        let record = |pid, time| ProgramResume {
            argv: vec!["nvim".to_owned()],
            cwd: None,
            pid,
            started: 1,
            uid: 1,
            time,
            tried: false,
            trusted: true,
            env: Vec::new(),
        };
        last.wants(ProgramResumeUpdate::Put(record(7, 5)));
        last.wants(ProgramResumeUpdate::Put(record(7, 4)));
        last.wants(ProgramResumeUpdate::Clear { pid: 8 });
        assert!(last.now().program.as_ref().is_some_and(|it| it.time == 5));
        let next = Last::of(Saved::of(last.write().as_ref()));
        assert_eq!(next.now(), &Saved::default());
        assert!(next.due().is_some(), "that is written too");
        last.wants(ProgramResumeUpdate::Clear { pid: 7 });
        assert_eq!(last.now().program, None);
    }

    #[test]
    fn only_the_conversation_it_has_is_forgotten() {
        let said = |id: &str, closed| Conversation {
            provider: "claude".to_owned(),
            native_id: id.to_owned(),
            closed,
        };
        let mut last = Last::default();
        last.talks(said("one", false));
        last.talks(said("two", false));
        last.talks(said("one", true));
        assert_eq!(last.now().conversation, Some(said("two", false)));
        let next = Last::of(Saved::of(last.write().as_ref()));
        assert_eq!(next.now().conversation, Some(said("two", false)));
        last.talks(said("two", true));
        assert_eq!(last.now().conversation, None);
    }
}
