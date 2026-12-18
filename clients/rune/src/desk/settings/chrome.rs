//! How the window's chrome behaves, by the person's choice: which corner
//! the notification stack keeps to, and whether the folded sidebar and
//! the tabs answer a resting pointer.

use rune::prefs::Prefs;

use crate::desk::Desk;

const CORNER: &str = "notice_corner";
const HOVER_PEEK: &str = "sidebar_hover_peek";
const TAB_PREVIEWS: &str = "tab_previews";

/// The corner of the panes the notification stack keeps to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum NoticeCorner {
    #[default]
    BottomLeading,
    BottomTrailing,
    TopLeading,
    TopTrailing,
}

impl NoticeCorner {
    /// Every corner, in the order Settings lists them.
    pub const ALL: [Self; 4] = [
        Self::BottomLeading,
        Self::BottomTrailing,
        Self::TopLeading,
        Self::TopTrailing,
    ];

    /// The id a corner is saved and picked by.
    pub const fn id(self) -> &'static str {
        match self {
            Self::BottomLeading => "bottom-left",
            Self::BottomTrailing => "bottom-right",
            Self::TopLeading => "top-left",
            Self::TopTrailing => "top-right",
        }
    }

    /// The corner `id` names; the default for one this build doesn't know.
    pub fn from_id(id: &str) -> Self {
        (Self::ALL.into_iter())
            .find(|corner| corner.id() == id)
            .unwrap_or_default()
    }

    /// What Settings calls it.
    pub const fn title(self) -> &'static str {
        match self {
            Self::BottomLeading => "Bottom left",
            Self::BottomTrailing => "Bottom right",
            Self::TopLeading => "Top left",
            Self::TopTrailing => "Top right",
        }
    }

    /// Whether the stack hangs from the top of the panes.
    pub const fn top(self) -> bool {
        matches!(self, Self::TopLeading | Self::TopTrailing)
    }

    /// Whether the stack keeps to the trailing side.
    pub const fn trailing(self) -> bool {
        matches!(self, Self::BottomTrailing | Self::TopTrailing)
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
}

impl Default for Chrome {
    fn default() -> Self {
        Self {
            notice_corner: NoticeCorner::default(),
            hover_peek: true,
            tab_previews: true,
        }
    }
}

impl Chrome {
    pub(super) fn load(prefs: &Prefs) -> Self {
        Self {
            notice_corner: (prefs.get::<String>(CORNER))
                .map_or_else(NoticeCorner::default, |id| NoticeCorner::from_id(&id)),
            hover_peek: prefs.get(HOVER_PEEK).unwrap_or(true),
            tab_previews: prefs.get(TAB_PREVIEWS).unwrap_or(true),
        }
    }
}

impl Desk {
    /// Keep the notification stack to `corner`.
    pub(crate) fn set_notice_corner(&mut self, corner: NoticeCorner) {
        self.settings.chrome.notice_corner = corner;
        let _ = self.prefs.set(CORNER, &corner.id().to_owned());
    }

    /// What Settings shows for the stack's corner.
    pub(crate) fn notice_corner_label(&self) -> String {
        self.settings.chrome.notice_corner.title().to_owned()
    }

    pub(crate) fn toggle_hover_peek(&mut self) {
        let on = !self.settings.chrome.hover_peek;
        self.settings.chrome.hover_peek = on;
        // One that is out now stays until the pointer leaves it.
        let _ = self.prefs.set(HOVER_PEEK, &on);
    }

    pub(crate) fn toggle_tab_previews(&mut self) {
        let on = !self.settings.chrome.tab_previews;
        self.settings.chrome.tab_previews = on;
        let _ = self.prefs.set(TAB_PREVIEWS, &on);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_corner_round_trips_by_its_id_and_an_unknown_one_is_the_default() {
        for corner in NoticeCorner::ALL {
            assert_eq!(NoticeCorner::from_id(corner.id()), corner);
        }
        assert_eq!(NoticeCorner::from_id("middle"), NoticeCorner::BottomLeading);
        assert!(NoticeCorner::TopTrailing.top() && NoticeCorner::TopTrailing.trailing());
        assert!(!NoticeCorner::BottomLeading.top() && !NoticeCorner::BottomLeading.trailing());
    }
}
