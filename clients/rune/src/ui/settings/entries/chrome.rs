//! Appearance's rows for how the chrome behaves: the notification
//! stack's corner, and what a resting pointer brings out.

use super::{Category, Choice, Desk, Row, Spec, desktop_only, never};
use crate::desk::NoticeCorner;
use phux_config_core::rune::TitleBar;

pub(super) const NOTICE_CORNER: Spec = Spec {
    category: Category::Appearance,
    title: "Notifications",
    detail: |_| "The corner of the panes where toasts, an agent's question and update notices stack.",
    aliases: "toast toasts notification stack position corner location place question update",
    shown: desktop_only,
    managed: never,
    row: Row::Choice(Choice {
        key: "settings-notice-corner",
        value: Desk::notice_corner_label,
        options: |_| {
            (NoticeCorner::ALL.iter())
                .map(|corner| (corner.id().to_owned(), corner.title().to_owned()))
                .collect()
        },
        current: |d| d.settings.chrome.notice_corner.id().to_owned(),
        pick: |d, id| d.set_notice_corner(NoticeCorner::from_id(id)),
    }),
};

pub(super) const HOVER_PEEK: Spec = Spec {
    category: Category::Appearance,
    title: "Peek sidebar on hover",
    detail: |_| {
        "With the sidebar folded, rest the pointer on the window's left edge to bring it out \
         over the panes."
    },
    aliases: "sidebar hover peek edge reveal folded hidden float",
    shown: desktop_only,
    managed: never,
    row: Row::Switch {
        key: "set-hover-peek",
        on: |d| d.settings.chrome.hover_peek,
        press: Desk::toggle_hover_peek,
    },
};

pub(super) const TAB_PREVIEWS: Spec = Spec {
    category: Category::Appearance,
    title: "Tab previews",
    detail: |_| "Rest the pointer on a tab to see what runs in it and whether it needs you.",
    aliases: "tab tabs hover preview card tooltip peek",
    shown: desktop_only,
    managed: never,
    row: Row::Switch {
        key: "set-tab-previews",
        on: |d| d.settings.chrome.tab_previews,
        press: Desk::toggle_tab_previews,
    },
};

pub(super) const HOVER_TOOLBAR: Spec = Spec {
    category: Category::Appearance,
    title: "Show toolbar on hover",
    detail: |_| {
        "Tabs and buttons hide until the pointer reaches the top edge, so the panes fill \
         the window."
    },
    aliases: "titlebar tab bar hide reveal edge to edge full window chrome",
    shown: |d| desktop_only(d) && !d.classic_tabs(),
    managed: |d| d.file.title_bar.is_some(),
    row: Row::Switch {
        key: "set-hover-toolbar",
        on: |d| d.settings.title_bar == TitleBar::Hover,
        press: Desk::toggle_hover_toolbar,
    },
};
