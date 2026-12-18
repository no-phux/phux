//! What's new: the notes behind the title bar's bell, and whether this
//! window has seen the newest one.

use super::Desk;

use std::sync::LazyLock;

/// One note: when, a headline, and a sentence or two.
#[derive(serde::Deserialize)]
pub(crate) struct Note {
    pub date: String,
    pub title: String,
    pub body: String,
}

/// Newest first, from `news.json`. The release train puts each release's
/// changes on top (`cargo xtask release`); a hand-written note can go there
/// too. The bell lights until the person opens the panel after it ships.
#[expect(
    clippy::expect_used,
    reason = "news.json is compiled in, and the tests parse it"
)]
pub(crate) static NOTES: LazyLock<Vec<Note>> = LazyLock::new(|| {
    let notes: Vec<Note> = serde_json::from_str(include_str!("../../news.json"))
        .expect("news.json is a list of notes");
    let mac = cfg!(target_os = "macos");
    notes.into_iter().filter(|n| shown_on(n, mac)).collect()
});

/// Whether a note is for this desktop: one whose title names the Mac
/// (`Mac`, `macOS`) is the Mac's alone.
// ponytail: reads the title the release train copies from the commit; add a
// platform field to news.json if a Mac-only change ever goes unnamed.
fn shown_on(note: &Note, mac: bool) -> bool {
    mac || !note
        .title
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| word == "Mac" || word == "macOS")
}

const SEEN: &str = "news_seen";

/// What the bell compares against: the newest note's date and title.
fn latest() -> String {
    NOTES
        .first()
        .map_or_default(|n| format!("{} {}", n.date, n.title))
}

/// The panel, while open, and whether the bell is lit.
#[derive(Debug)]
pub struct News {
    pub open: bool,
    pub unread: bool,
}

impl News {
    /// Lit when the newest note arrived after the panel was last opened.
    pub(super) fn load(prefs: &rune::prefs::Prefs) -> Self {
        Self {
            open: false,
            unread: prefs.get::<String>(SEEN) != Some(latest()),
        }
    }
}

impl Desk {
    pub fn toggle_news(&mut self) {
        if self.news.open {
            self.close_news();
            return;
        }
        self.news.open = true;
        self.news.unread = false;
        let _ = self.prefs.set(SEEN, &latest());
    }

    /// A first run has nothing new to tell: the bell starts out, and lights
    /// for the next release.
    pub(super) fn first_run_news(&mut self) {
        if self.prefs.get::<String>(SEEN).is_none() {
            self.news.unread = false;
            let _ = self.prefs.set(SEEN, &latest());
        }
    }

    pub fn close_news(&mut self) {
        if self.news.open {
            self.retire_phone_dismissal();
        }
        self.news.open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_the_panel_puts_the_bell_out_for_good() {
        let mut desk = crate::test_support::settings_window();
        desk.settings_open = false;
        desk.news.unread = true;
        desk.toggle_news();
        assert!(desk.news.open && !desk.news.unread);
        assert_eq!(desk.prefs.get::<String>(SEEN), Some(latest()));
        desk.close_news();
        assert!(!desk.news.open);
        let mut prefs = rune::prefs::Prefs::memory();
        prefs.set(SEEN, "an older note").unwrap();
        assert!(News::load(&prefs).unread);
        prefs.set(SEEN, &latest()).unwrap();
        assert!(!News::load(&prefs).unread);
    }

    #[test]
    fn notes_run_newest_first() {
        assert!(NOTES.windows(2).all(|w| w[0].date >= w[1].date));
    }

    #[test]
    fn notes_about_the_mac_stay_on_the_mac() -> Result<(), String> {
        let note = |title: &str| Note {
            date: "2026-12-12".to_owned(),
            title: title.to_owned(),
            body: String::new(),
        };
        for title in [
            "A Mac session switch finishes before your script continues",
            "Follow macOS text size and go narrower",
        ] {
            if shown_on(&note(title), false) || !shown_on(&note(title), true) {
                return Err(format!("{title} is the Mac's alone"));
            }
        }
        for title in [
            "Undo closing panes, tabs and sessions",
            "Machines keep their colour",
        ] {
            if !shown_on(&note(title), false) {
                return Err(format!("{title} is for every desktop"));
            }
        }
        Ok(())
    }
}
