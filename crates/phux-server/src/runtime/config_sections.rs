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
        }
    }

    /// Re-read the config: the sections that differ from the last applied
    /// one, and the re-read to [`Self::commit`] once it is applied. `None`
    /// without a reader or when the re-read fails.
    pub(crate) fn reread(&self) -> Option<(Vec<String>, Map<String, Value>)> {
        let next = sections(&(self.read.as_ref()?)().ok()?);
        Some((changed(&self.last, &next), next))
    }

    /// Remember `next` as the applied config.
    pub(crate) fn commit(&mut self, next: Map<String, Value>) {
        self.last = next;
    }
}

fn sections(config: &phux_config::Config) -> Map<String, Value> {
    match serde_json::to_value(config) {
        Ok(Value::Object(sections)) => sections,
        _ => Map::new(),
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
    use super::{ConfigSections, changed, sections};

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
        let (first, next) = tracker.reread().ok_or("re-read")?;
        assert_eq!(first, ["labs"]);
        let (again, _) = tracker.reread().ok_or("re-read")?;
        assert_eq!(again, ["labs"]);
        tracker.commit(next);
        let (after, _) = tracker.reread().ok_or("re-read")?;
        assert!(after.is_empty());
        assert!(ConfigSections::default().reread().is_none());
        Ok(())
    }
}
