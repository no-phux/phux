//! Stops for time or memory, counted per plugin for the run: a save starts
//! a stopped plugin again until its [`MAX_STOPS`]th stop, which holds it
//! off until the person reloads it from its card.

use super::PluginUi;

/// How many stops for time or memory in one run keep a plugin off until
/// the person reloads it.
pub(crate) const MAX_STOPS: u8 = 3;

impl PluginUi {
    /// The person started `id` again: its stops are forgotten.
    pub(super) fn forgive(&mut self, id: &str) {
        self.stops.remove(id);
        self.held.remove(id);
    }

    /// Count each new stop for time or memory; the [`MAX_STOPS`]th holds
    /// the plugin off. True when one was counted.
    pub(super) fn count_stops(&mut self) -> bool {
        let mut counted = false;
        for running in &mut self.running {
            if running.counted || running.reg.breach.borrow().is_none() {
                continue;
            }
            running.counted = true;
            counted = true;
            let stops = self.stops.entry(running.found.id.clone()).or_default();
            *stops = stops.saturating_add(1);
            if *stops >= MAX_STOPS {
                running.held = true;
                self.held.insert(running.found.id.clone());
            }
        }
        counted
    }
}
