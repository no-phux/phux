//! Appearance's rows for how the chrome behaves: the notification
//! stack's corner, and what a resting pointer brings out.

use super::{Category, Choice, Desk, Row, Spec, desktop_only};
use crate::desk::{notice_corner, notice_corner_title};
use phux_config_core::rune::{NoticeCorner, TitleBar};

pub(super) const NOTICE_CORNER: Spec = Spec {
    category: Category::Appearance,
    title: "Notifications",
    detail: |_| "The corner of the panes where toasts, an agent's question and update notices stack.",
    aliases: "toast toasts notification stack position corner location place question update",
    shown: desktop_only,
    managed: |d| d.file.notifications_corner.is_some(),
    row: Row::Choice(Choice {
        key: "settings-notice-corner",
        value: Desk::notice_corner_label,
        options: |_| {
            (NoticeCorner::ALL.iter())
                .map(|&corner| {
                    (
                        corner.id().to_owned(),
                        notice_corner_title(corner).to_owned(),
                    )
                })
                .collect()
        },
        current: |d| d.settings.chrome.notice_corner.id().to_owned(),
        pick: |d, id| d.set_notice_corner(notice_corner(id)),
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
    managed: |d| d.file.sidebar_hover_peek.is_some(),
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
    managed: |d| d.file.tab_previews.is_some(),
    row: Row::Switch {
        key: "set-tab-previews",
        on: |d| d.settings.chrome.tab_previews,
        press: Desk::toggle_tab_previews,
    },
};

pub(super) const FOLDED_TABS: Spec = Spec {
    category: Category::Appearance,
    title: "Keep tabs shown with the sidebar folded",
    detail: |_| {
        "With the sidebar folded, the toolbar and its tabs stay at the top even when the \
         toolbar otherwise shows on hover."
    },
    aliases: "tabs top titlebar toolbar hover folded collapsed sidebar visible pin",
    shown: desktop_only,
    managed: |d| d.file.folded_tabs_shown.is_some(),
    row: Row::Switch {
        key: "set-folded-tabs",
        on: |d| d.settings.chrome.folded_tabs,
        press: Desk::toggle_folded_tabs,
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
    shown: desktop_only,
    managed: |d| d.file.title_bar.is_some(),
    row: Row::Switch {
        key: "set-hover-toolbar",
        on: |d| d.settings.title_bar == TitleBar::Hover,
        press: Desk::toggle_hover_toolbar,
    },
};
