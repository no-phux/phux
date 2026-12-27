//! Per-host themes: `[[remote]] theme` and `[host] theme` name the theme a
//! client wears while it views that machine, so a production box can look
//! unlike the rest. Unset everywhere, nothing changes.

use crate::Config;

impl Config {
    /// The theme `host` asks for: a `[[remote]]` name, or `None` for this
    /// machine (`[host] theme`). `None` keeps `[theme]`.
    #[must_use]
    pub fn host_theme(&self, host: Option<&str>) -> Option<&str> {
        let theme = match host {
            None => self.host.theme.as_deref(),
            Some(name) => self
                .remote
                .iter()
                .find(|r| r.name == name)?
                .theme
                .as_deref(),
        };
        theme.filter(|name| !name.trim().is_empty())
    }
}
