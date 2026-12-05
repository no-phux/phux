//! One prepared normalized intent per replacement, even when it is rejected.
use super::TuiSettings;
use std::path::Path;

impl TuiSettings {
    /// Rejected settings never replace native registrations. Keep the attempted
    /// catalog and reason separately so health can report retained activity.
    pub(crate) fn reload_in_place(&mut self, path: &Path) -> Result<(), String> {
        let result = self.prepare_reload(path);
        match result {
            Ok(new) => {
                self.adopt_reload(new);
                Ok(())
            }
            Err(reason) => {
                self.health.rejected = Some(reason.clone());
                Err(reason)
            }
        }
    }

    fn prepare_reload(&mut self, path: &Path) -> Result<Self, String> {
        let source = super::source::load(path).map_err(|error| error.to_string())?;
        let mut catalog = crate::attach::plugin_catalog::snapshot(&source.cfg, path);
        catalog.generation = self.health.configured.generation.saturating_add(1);
        self.health.configured = catalog.clone();
        // Strict validation, native builders and retained-source evidence all
        // use this SAME parsed declaration/root; no diagnostic-side reread.
        Self::strict_catalog(&source.cfg, path, catalog, &source.global_unbound)
    }
}
