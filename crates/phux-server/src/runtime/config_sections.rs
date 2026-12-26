//! Which top-level config sections a reload changed, so `phux config
//! reload` can name them: the config the server last applied, by section,
//! and where a reload re-reads it.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde_json::{Map, Value};

type ConfigReader = dyn Fn() -> Result<phux_config::Config, String> + Send + Sync;

/// The last applied config by top-level section (`theme`, `keybindings`,
/// ...). The default has no reader, so a reload names nothing.
#[derive(Clone, Default)]
pub struct ConfigSections {
    read: Option<Arc<ConfigReader>>,
    last: Map<String, Value>,
    /// What the server started with, which [`AT_START`] still runs by.
    boot: Map<String, Value>,
}

/// What the server reads once, when it starts: a section, or a key of `[defaults]`.
const AT_START: &[&str] = &[
    "forward",
    "limits",
    "policy",
    "restore",
    "voice",
    "defaults.approval-max-pending",
    "defaults.approval-max-pending-total",
    "defaults.approval-ttl-secs",
    "defaults.browser-shim",
    "defaults.event-journal-bytes",
    "defaults.event-journal-entries",
    "defaults.retain-on-exit",
    "defaults.retain-on-exit-max",
    "defaults.retain-on-exit-max-secs",
    "defaults.retain-on-exit-secs",
    "defaults.shell-integration",
];

/// A config read again, to apply and then [`ConfigSections::commit`].
pub(crate) struct Reread {
    /// The sections that differ from the last applied config.
    pub(crate) changed: Vec<String>,
    /// Why each changed setting that waits for the next start does.
    pub(crate) waiting: Vec<String>,
    pub(crate) config: phux_config::Config,
    next: Map<String, Value>,
}

impl std::fmt::Debug for ConfigSections {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ConfigSections(..)")
    }
}

impl ConfigSections {
    /// Start from `boot`, the config the server loaded, and re-read with
    /// `read` on each reload.
    #[must_use]
    pub fn new(
        boot: &phux_config::Config,
        read: impl Fn() -> Result<phux_config::Config, String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            read: Some(Arc::new(read)),
            last: sections(boot),
            boot: sections(boot),
        }
    }

    /// Re-read the config. `None` without a reader, `Err` says what is wrong
    /// with it.
    pub(crate) fn reread(&self) -> Option<Result<Reread, String>> {
        let read = self.read.as_ref()?;
        Some(read().map(|config| self.compared(config)))
    }

    fn compared(&self, config: phux_config::Config) -> Reread {
        let next = sections(&config);
        Reread {
            changed: changed(&self.last, &next),
            waiting: AT_START
                .iter()
                .filter(|key| setting(&self.boot, key) != setting(&next, key))
                .map(|key| format!("{key} is read when the server starts"))
                .collect(),
            config,
            next,
        }
    }

    /// Remember `reread` as the applied config.
    pub(crate) fn commit(&mut self, reread: Reread) {
        self.last = reread.next;
    }
}

fn sections(config: &phux_config::Config) -> Map<String, Value> {
    match serde_json::to_value(config) {
        Ok(Value::Object(sections)) => sections,
        _ => Map::new(),
    }
}

fn setting<'a>(config: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    match key.split_once('.') {
        Some((section, key)) => config.get(section)?.get(key),
        None => config.get(key),
    }
}

/// The section names whose values differ, sorted.
fn changed(last: &Map<String, Value>, next: &Map<String, Value>) -> Vec<String> {
    let names: BTreeSet<&String> = last.keys().chain(next.keys()).collect();
    names
        .into_iter()
        .filter(|name| last.get(*name) != next.get(*name))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{AT_START, ConfigSections, changed, sections, setting};

    fn parse(toml: &str) -> Result<phux_config::Config, String> {
        phux_config::parse_with_defaults(toml, std::path::Path::new("config.toml"))
            .map_err(|err| err.to_string())
    }

    #[test]
    fn names_only_the_sections_that_differ() -> Result<(), String> {
        let boot = parse("[theme]\nfg = \"#000000\"\n")?;
        let edited = parse("[theme]\nfg = \"#ffffff\"\n[labs]\nresync-logs = true\n")?;
        assert_eq!(
            changed(&sections(&boot), &sections(&edited)),
            ["labs", "theme"]
        );
        assert!(changed(&sections(&boot), &sections(&boot)).is_empty());
        Ok(())
    }

    /// Only a committed re-read moves the baseline: a refused reload is
    /// diffed against the config still running.
    #[test]
    fn the_baseline_moves_only_on_commit() -> Result<(), String> {
        let boot = parse("")?;
        let mut tracker = ConfigSections::new(&boot, || parse("[labs]\nresync-logs = true\n"));
        let first = tracker.reread().ok_or("re-read")??;
        assert_eq!(first.changed, ["labs"]);
        let again = tracker.reread().ok_or("re-read")??;
        assert_eq!(again.changed, ["labs"]);
        tracker.commit(first);
        let after = tracker.reread().ok_or("re-read")??;
        assert!(after.changed.is_empty() && after.waiting.is_empty());
        assert!(ConfigSections::default().reread().is_none());
        Ok(())
    }

    /// Reloading twice does not make a setting apply that is read at start.
    #[test]
    fn a_setting_read_at_start_waits_however_often_it_is_reloaded() -> Result<(), String> {
        const EDITED: &str = "[defaults]\nshell = \"/bin/sh\"\nretain-on-exit = true\n[voice]\ntranscriber = [\"x\"]\n";
        let mut tracker = ConfigSections::new(&parse("")?, || parse(EDITED));
        let waits = [
            "voice is read when the server starts",
            "defaults.retain-on-exit is read when the server starts",
        ];
        for _ in 0..2 {
            let reread = tracker.reread().ok_or("re-read")??;
            assert_eq!(reread.waiting, waits);
            tracker.commit(reread);
        }
        // Every key named here is one that a config has.
        let boot = sections(&parse("")?);
        let unknown = AT_START.iter().find(|key| setting(&boot, key).is_none());
        assert_eq!(unknown, None);
        Ok(())
    }
}
