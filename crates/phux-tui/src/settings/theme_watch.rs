//! Live theme edits: the selected `colors.toml` is stat-ed once a second on
//! the loop's housekeeping timer, and the config is reloaded in place only
//! when its name, size or save time changed and the new text still loads.
//! A save that does not parse keeps the last good theme on screen.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// How often the selected theme file is looked at.
const CHECK_EVERY: Duration = Duration::from_secs(1);

/// What a save changes, cheaply: size and save time.
type Stamp = Option<(u64, Option<SystemTime>)>;

fn stamp(path: &Path) -> Stamp {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()))
}

/// The selected theme file and the stamp it was last judged at.
#[derive(Debug, Default)]
pub(crate) struct ThemeWatch {
    path: Option<PathBuf>,
    seen: Stamp,
    next: Option<Instant>,
}

impl ThemeWatch {
    /// Watch `path` (none: nothing to watch, no timer), taking its stamp now.
    pub(crate) fn new(path: Option<PathBuf>) -> Self {
        let seen = path.as_deref().and_then(stamp);
        let next = path.is_some().then(|| Instant::now() + CHECK_EVERY);
        Self { path, seen, next }
    }

    /// Follow a reload: the same file keeps its stamp, so the reload that
    /// just read it is not repeated; another file starts fresh.
    pub(crate) fn follow(&mut self, path: Option<PathBuf>) {
        if self.path != path {
            *self = Self::new(path);
        }
    }

    /// The file being watched.
    pub(crate) fn path(&self) -> Option<PathBuf> {
        self.path.clone()
    }

    /// When the next look is due; `None` while no theme file is selected.
    pub(crate) const fn deadline(&self) -> Option<Instant> {
        self.next
    }

    /// Look at the file if a look is due at `now`. True when it changed and
    /// the new text loads, so the caller reloads the config.
    pub(crate) fn changed(&mut self, now: Instant) -> bool {
        let Some(path) = self.path.as_deref() else {
            return false;
        };
        if self.next.is_some_and(|next| now < next) {
            return false;
        }
        self.next = Some(now + CHECK_EVERY);
        let current = stamp(path);
        if current == self.seen {
            return false;
        }
        self.seen = current;
        match phux_config::theme::load_file(path) {
            Ok(_) => true,
            Err(err) => {
                tracing::debug!(error = %err, "edited theme does not load; keeping the last good one");
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::Theme;

    type Check = Result<(), Box<dyn std::error::Error>>;

    fn colors(accent: &str) -> String {
        format!(
            "mode = \"dark\"\naccent = \"{accent}\"\nselection = \"#292e42\"\nmuted = \"#414868\"\n\
             background = \"#1a1b26\"\nforeground = \"#a9b1d6\"\nbright_foreground = \"#c0caf5\"\n\
             red = \"#f7768e\"\nyellow = \"#e0af68\"\ngreen = \"#9ece6a\"\n\
             cyan = \"#449dab\"\nblue = \"#7aa2f7\"\nmagenta = \"#ad8ee6\"\n"
        )
    }

    /// Save `text` and move the save time on, as a real later save would.
    fn save(path: &Path, text: &str, secs: u64) -> Check {
        std::fs::write(path, text)?;
        let when = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + secs);
        std::fs::File::options()
            .write(true)
            .open(path)?
            .set_modified(when)?;
        Ok(())
    }

    fn theme_at(path: &Path) -> Result<Theme, Box<dyn std::error::Error>> {
        let mut cfg = phux_config::ThemeCfg::default();
        cfg.slots
            .insert("file".to_owned(), path.display().to_string());
        Ok(Theme::resolve(&cfg, &[])?)
    }

    #[test]
    fn an_edited_theme_file_reloads_with_the_new_colour() -> Check {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("colors.toml");
        save(&path, &colors("#ff0000"), 0)?;
        let before = theme_at(&path)?;
        let mut watch = ThemeWatch::new(Some(path.clone()));
        let t0 = Instant::now();

        save(&path, &colors("#00ff00"), 5)?;
        assert!(watch.changed(t0 + Duration::from_secs(2)));
        assert_ne!(theme_at(&path)?.accent, before.accent);
        Ok(())
    }

    #[test]
    fn a_save_that_does_not_parse_keeps_the_last_good_theme() -> Check {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("colors.toml");
        save(&path, &colors("#ff0000"), 0)?;
        let mut watch = ThemeWatch::new(Some(path.clone()));
        let t0 = Instant::now();

        save(&path, "accent = [broken", 5)?;
        assert!(!watch.changed(t0 + Duration::from_secs(2)), "no reload");
        // The broken text is judged once, then left alone.
        assert!(!watch.changed(t0 + Duration::from_secs(4)));
        // The session's theme is only replaced by a reload, which never ran;
        // and a reload now would be refused, so the old config would stay.
        assert!(theme_at(&path).is_err(), "the saved text is not a theme");

        save(&path, &colors("#00ff00"), 9)?;
        assert!(
            watch.changed(t0 + Duration::from_secs(6)),
            "the fix applies"
        );
        Ok(())
    }

    #[test]
    fn an_unchanged_file_is_not_read_or_reloaded() -> Check {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("colors.toml");
        save(&path, &colors("#ff0000"), 0)?;
        let mut watch = ThemeWatch::new(Some(path));
        let t0 = Instant::now();

        assert!(!watch.changed(t0), "not due yet");
        assert!(!watch.changed(t0 + Duration::from_secs(2)));
        assert!(!watch.changed(t0 + Duration::from_secs(4)));
        // Nothing selected: no timer at all.
        assert!(ThemeWatch::new(None).deadline().is_none());
        Ok(())
    }

    #[test]
    fn following_a_reload_of_the_same_file_keeps_its_stamp() -> Check {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("colors.toml");
        save(&path, &colors("#ff0000"), 0)?;
        let mut watch = ThemeWatch::new(Some(path.clone()));
        let t0 = Instant::now();
        save(&path, &colors("#00ff00"), 5)?;
        assert!(watch.changed(t0 + Duration::from_secs(2)));
        watch.follow(Some(path));
        assert!(!watch.changed(t0 + Duration::from_secs(4)));
        Ok(())
    }
}
