//! Programs of plugins that read what an agent and a person said (`[[talks]]`),
//! for agents that have no server of their own.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::Path;
use std::sync::{Arc, Mutex};

use phux_talk::Reader;
use tokio::sync::watch;

use super::super::makers::command_of;
use super::lock;
use crate::plugin_startup::Owner;

/// One of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Talker {
    /// The agent whose conversations it reads.
    pub(crate) provider: String,
    /// How it is started. `phux` as the first word is this program.
    pub(crate) command: Vec<OsString>,
    /// The variables of the agent that it gets.
    pub(crate) env: Vec<String>,
    /// The plugin that names it.
    pub(crate) owner: Owner,
}

/// All of them, by the agent.
#[derive(Debug, Default)]
pub(in crate::server) struct Talkers(Mutex<BTreeMap<String, Allowed>>);

/// One that may run. Those that do end with this.
#[derive(Debug)]
struct Allowed {
    talker: Talker,
    reader: Reader,
    _may: watch::Sender<()>,
}

impl Talkers {
    /// These count from now on, the first of each agent, and what others read
    /// is over. `plugins` is where a plugin keeps what is its own. Says whether
    /// anything is new.
    pub(in crate::server) fn are(&self, talkers: Vec<Talker>, plugins: &Path) -> bool {
        // Held to the end: whoever looks meanwhile would find none.
        let mut now = lock(&self.0);
        let mut had = std::mem::take(&mut *now);
        let before = had.len();
        let mut is_new = false;
        let mut all = BTreeMap::new();
        for talker in talkers {
            if all.contains_key(&talker.provider) {
                tracing::warn!(
                    provider = talker.provider,
                    "two plugins read it: the first counts"
                );
                continue;
            }
            let same = had.remove(&talker.provider);
            let same = same.filter(|had| had.talker == talker);
            is_new |= same.is_none();
            let one = same.unwrap_or_else(|| Allowed::new(talker, plugins));
            all.insert(one.talker.provider.clone(), one);
        }
        let is_new = is_new || before != all.len();
        *now = all;
        is_new
    }

    /// The one for the conversations of `provider`.
    pub(super) fn reader(&self, provider: &str) -> Option<Reader> {
        let all = lock(&self.0);
        all.get(provider).map(|one| one.reader.clone())
    }
}

impl Allowed {
    fn new(talker: Talker, plugins: &Path) -> Self {
        let (may, allowed) = watch::channel(());
        let (command, owner) = (talker.command.clone(), talker.owner.clone());
        let plugins = plugins.to_owned();
        let starts = move || {
            let mut command = command_of(&command)?;
            owner.has(&mut command, &plugins)?;
            Ok(command)
        };
        let reader = Reader {
            provider: talker.provider.clone(),
            env: talker.env.clone(),
            starts: Arc::new(starts),
            allowed,
        };
        Self {
            talker,
            reader,
            _may: may,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talker(provider: &str, plugin: &str) -> Talker {
        Talker {
            provider: provider.to_owned(),
            command: vec!["true".into()],
            env: Vec::new(),
            owner: Owner {
                id: plugin.to_owned(),
                name: plugin.to_owned(),
                version: "1".to_owned(),
                root: "/".into(),
            },
        }
    }

    /// Whether it may still run.
    fn may(reader: &Reader) -> bool {
        reader.allowed.has_changed().is_ok()
    }

    #[test]
    fn what_stays_goes_on_and_what_goes_is_over() {
        let (all, at) = (Talkers::default(), Path::new("/"));
        assert!(!all.are(Vec::new(), at));
        assert!(all.are(
            vec![talker("a", "one"), talker("b", "one"), talker("a", "two")],
            at
        ));
        let readers = ["a", "b"].map(|one| all.reader(one).unwrap_or_else(|| panic!("no {one}")));
        assert!(!all.are(vec![talker("a", "one"), talker("b", "one")], at));
        assert!(readers.iter().all(may));
        assert!(all.are(vec![talker("a", "two"), talker("b", "one")], at));
        assert_eq!(readers.each_ref().map(may), [false, true]);
        assert!(all.are(Vec::new(), at));
        assert!(!may(&readers[1]) && all.reader("b").is_none());
    }
}
