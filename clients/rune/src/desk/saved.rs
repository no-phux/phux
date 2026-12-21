//! A window's handle on the app's saved settings.
//!
//! Every window keeps its own [`Prefs`], and a change rewrites the file whole
//! from that handle's copy. With two windows open, one window's change would
//! undo every change the other made since it opened, so each change reads
//! the file again first. Reads stay in memory.

use std::ops::Deref;

use rune::prefs::{Prefs, PrefsError};
use serde::Serialize;

use crate::prefs_value;

pub(super) struct Saved(Prefs);

impl Saved {
    /// Merge a change to one entry without replacing another window's edits.
    pub(super) fn update<T: Serialize + serde::de::DeserializeOwned + Default>(
        &mut self,
        key: &str,
        edit: impl FnOnce(&mut T),
    ) -> Result<T, PrefsError> {
        self.reread();
        let mut value = prefs_value::get(&self.0, key).unwrap_or_default();
        edit(&mut value);
        prefs_value::set(&mut self.0, key, &value)?;
        Ok(value)
    }

    /// Set `key` over what the file holds now, and save.
    pub(super) fn set<T: Serialize + ?Sized>(
        &mut self,
        key: &str,
        value: &T,
    ) -> Result<(), PrefsError> {
        self.reread();
        prefs_value::set(&mut self.0, key, value)
    }

    /// Forget `key` over what the file holds now, and save.
    pub(super) fn remove(&mut self, key: &str) -> Result<(), PrefsError> {
        self.reread();
        self.0.remove(key)
    }

    /// What another window saved since this one last read the file.
    pub(super) fn reread(&mut self) {
        if let Some(path) = self.0.path().map(std::path::Path::to_path_buf) {
            self.0 = Prefs::at(path);
        }
    }
}

impl From<Prefs> for Saved {
    fn from(prefs: Prefs) -> Self {
        Self(prefs)
    }
}

impl Deref for Saved {
    type Target = Prefs;

    fn deref(&self) -> &Prefs {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_keeps_what_another_window_saved_since() {
        let dir = tempfile::TempDir::new().expect("a scratch directory");
        let file = dir.path().join("prefs.json");
        let mut first = Saved::from(Prefs::at(&file));
        let mut second = Saved::from(Prefs::at(&file));
        first.set("font_size", &15.0).expect("saved");
        second.set("sidebar_open", &false).expect("saved");
        let read = Prefs::at(&file);
        assert_eq!(read.get::<f32>("font_size"), Some(15.0), "not undone");
        assert_eq!(read.get::<bool>("sidebar_open"), Some(false));
        assert_eq!(second.get::<f32>("font_size"), Some(15.0), "read again");
    }

    #[test]
    fn a_removal_keeps_what_another_window_saved_since() {
        let dir = tempfile::TempDir::new().expect("a scratch directory");
        let file = dir.path().join("prefs.json");
        let mut first = Saved::from(Prefs::at(&file));
        let mut second = Saved::from(Prefs::at(&file));
        second.set("sidebar_width", &300.0).expect("saved");
        first.set("font_size", &15.0).expect("saved");
        second.remove("sidebar_width").expect("saved");
        let read = Prefs::at(&file);
        assert_eq!(read.get::<f32>("font_size"), Some(15.0), "not undone");
        assert_eq!(read.get::<f32>("sidebar_width"), None);
    }

    #[test]
    fn a_memory_store_keeps_its_own_values() {
        let mut prefs = Saved::from(Prefs::memory());
        prefs.set("theme", "dark").expect("in memory");
        assert_eq!(prefs.get::<String>("theme").as_deref(), Some("dark"));
    }
}
