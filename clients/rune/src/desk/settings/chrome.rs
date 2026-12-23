//! How the window's chrome behaves, by the person's choice: which corner
//! the notification stack keeps to, and whether the folded sidebar and
//! the tabs answer a resting pointer.

use phux_config_core::rune::{NoticeCorner, RuneCfg};
use rune::prefs::Prefs;

use crate::desk::Desk;

const CORNER: &str = "notice_corner";
const HOVER_PEEK: &str = "sidebar_hover_peek";
const TAB_PREVIEWS: &str = "tab_previews";
const FOLDED_TABS: &str = "folded_tabs_shown";

/// The corner `id` names; the default for one this build doesn't know.
pub(crate) fn corner(id: &str) -> NoticeCorner {
    (NoticeCorner::ALL.into_iter())
        .find(|corner| corner.id() == id)
        .unwrap_or_default()
}

/// What Settings calls a corner.
pub(crate) const fn corner_title(corner: NoticeCorner) -> &'static str {
    match corner {
        NoticeCorner::BottomLeft => "Bottom left",
        NoticeCorner::BottomRight => "Bottom right",
        NoticeCorner::TopLeft => "Top left",
        NoticeCorner::TopRight => "Top right",
    }
}

/// The chrome's chosen behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chrome {
    /// Where the notification stack sits on a desktop window.
    pub notice_corner: NoticeCorner,
    /// Whether a pointer resting on the window's edge brings out the
    /// folded sidebar.
    pub hover_peek: bool,
    /// Whether a pointer resting on a tab shows its preview.
    pub tab_previews: bool,
    /// Whether a folded sidebar keeps the title bar, and its tabs, shown
    /// when the toolbar otherwise waits for the pointer.
    pub folded_tabs: bool,
}

impl Default for Chrome {
    fn default() -> Self {
        Self {
            notice_corner: NoticeCorner::default(),
            hover_peek: true,
            tab_previews: true,
            folded_tabs: true,
        }
    }
}

impl Chrome {
    pub(super) fn load(prefs: &Prefs) -> Self {
        Self {
            notice_corner: (prefs.get::<String>(CORNER))
                .map_or_else(NoticeCorner::default, |id| corner(&id)),
            hover_peek: prefs.get(HOVER_PEEK).unwrap_or(true),
            tab_previews: prefs.get(TAB_PREVIEWS).unwrap_or(true),
            folded_tabs: prefs.get(FOLDED_TABS).unwrap_or(true),
        }
    }

    pub(super) fn over(self, file: &RuneCfg) -> Self {
        Self {
            notice_corner: file.notifications_corner.unwrap_or(self.notice_corner),
            hover_peek: file.sidebar_hover_peek.unwrap_or(self.hover_peek),
            tab_previews: file.tab_previews.unwrap_or(self.tab_previews),
            folded_tabs: file.folded_tabs_shown.unwrap_or(self.folded_tabs),
        }
    }

    /// These choices in a `[rune]` table, each only when it isn't its
    /// default, so the table still loads in a phux that predates them.
    pub(super) fn table(self, table: &mut RuneCfg) {
        let default = Self::default();
        table.notifications_corner =
            (self.notice_corner != default.notice_corner).then_some(self.notice_corner);
        table.sidebar_hover_peek = (!self.hover_peek).then_some(false);
        table.tab_previews = (!self.tab_previews).then_some(false);
        table.folded_tabs_shown = (!self.folded_tabs).then_some(false);
    }
}

impl Desk {
    /// Keep the notification stack to `corner`.
    pub(crate) fn set_notice_corner(&mut self, corner: NoticeCorner) {
        if self.file_managed(self.file.notifications_corner.is_some()) {
            return;
        }
        self.settings.chrome.notice_corner = corner;
        let _ = self.prefs.set(CORNER, &corner.id().to_owned());
    }

    /// What Settings shows for the stack's corner.
    pub(crate) fn notice_corner_label(&self) -> String {
        corner_title(self.settings.chrome.notice_corner).to_owned()
    }

    pub(crate) fn toggle_hover_peek(&mut self) {
        if self.file_managed(self.file.sidebar_hover_peek.is_some()) {
            return;
        }
        let on = !self.settings.chrome.hover_peek;
        self.settings.chrome.hover_peek = on;
        // One that is out now stays until the pointer leaves it.
        let _ = self.prefs.set(HOVER_PEEK, &on);
    }

    pub(crate) fn toggle_tab_previews(&mut self) {
        if self.file_managed(self.file.tab_previews.is_some()) {
            return;
        }
        let on = !self.settings.chrome.tab_previews;
        self.settings.chrome.tab_previews = on;
        let _ = self.prefs.set(TAB_PREVIEWS, &on);
    }

    pub(crate) fn toggle_folded_tabs(&mut self) {
        if self.file_managed(self.file.folded_tabs_shown.is_some()) {
            return;
        }
        let on = !self.settings.chrome.folded_tabs;
        self.settings.chrome.folded_tabs = on;
        let _ = self.prefs.set(FOLDED_TABS, &on);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_corner_round_trips_by_its_id_and_an_unknown_one_is_the_default() {
        for each in NoticeCorner::ALL {
            assert_eq!(corner(each.id()), each);
        }
        assert_eq!(corner("middle"), NoticeCorner::BottomRight);
    }

    #[test]
    fn the_file_wins_and_the_table_writes_only_what_differs() {
        let mut table = RuneCfg::default();
        Chrome::default().table(&mut table);
        assert_eq!(table, RuneCfg::default());
        let file = RuneCfg {
            notifications_corner: Some(NoticeCorner::TopRight),
            tab_previews: Some(false),
            ..RuneCfg::default()
        };
        let chrome = Chrome::default().over(&file);
        assert_eq!(chrome.notice_corner, NoticeCorner::TopRight);
        assert!(chrome.hover_peek && !chrome.tab_previews);
        chrome.table(&mut table);
        assert_eq!(table, file);
    }
}
