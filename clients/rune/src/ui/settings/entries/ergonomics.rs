//! Saved keyboard tools and session chrome choices.
use super::{Category, Desk, Row, Spec, always, desktop_only, never};

pub(super) const CLASSIC_TABS: Spec = Spec {
    category: Category::Appearance,
    title: "Classic tabs",
    detail: |_| "Hide the sidebar. Keep tabs and the new tab button at the top, even with one tab.",
    aliases: "layout traditional tabs on top tab bar no sidebar panes",
    shown: Desk::has_desktop_toolbar,
    managed: never,
    row: Row::Switch {
        key: "set-classic-tabs",
        on: Desk::classic_tabs,
        press: Desk::toggle_classic_tabs,
    },
};

pub(super) const SQUARE_CORNERS: Spec = Spec {
    category: Category::Appearance,
    title: "Square corners",
    detail: |_| "Give phux’s phone controls, cards, and sheets square corners.",
    aliases: "ios mobile phone rounding radius shape",
    shown: |d| d.phone.is_some(),
    managed: never,
    row: Row::Switch {
        key: "set-square-phone-corners",
        on: |d| d.settings.square_phone_corners,
        press: Desk::toggle_square_phone_corners,
    },
};

pub(super) const GLASS: Spec = Spec {
    category: Category::Appearance,
    title: "Liquid Glass",
    detail: |_| "Glass behind the window chrome. Reduce Transparency and Increase Contrast take priority.",
    aliases: "glass transparency material native macos blur",
    shown: |d| cfg!(target_os = "macos") && desktop_only(d),
    managed: |d| d.file.glass.is_some(),
    row: Row::Choice(super::choice::GLASS_CHOICE),
};

pub(super) const MOTION: Spec = Spec {
    category: Category::Appearance,
    title: "Animation",
    detail: |_| "Snappy is a little faster. The system's Reduce Motion setting always turns motion off.",
    aliases: "motion animation speed snappy natural off springs reduce fast slow",
    shown: always,
    managed: |d| d.file.motion.is_some(),
    row: Row::Choice(super::choice::MOTION_CHOICE),
};

pub(super) const PIN_ARROWS: Spec = Spec {
    category: Category::Terminal,
    title: "Pin the arrow pad",
    detail: |_| "Keep the draggable arrow pad beside the keyboard button. Large text and field editing keep it in the scrolling strip for room.",
    aliases: "phone keyboard accessory cursor arrows pinned scroll",
    shown: |d| d.phone.is_some(),
    managed: never,
    row: Row::Switch {
        key: "set-pin-arrows",
        on: |d| d.settings.pin_arrows,
        press: Desk::toggle_pin_arrows,
    },
};

pub(super) const ACCESSORY_SYMBOLS: Spec = Spec {
    category: Category::Terminal,
    title: "Shell symbols in the key bar",
    detail: |_| "Show pipe, tilde, slash and hyphen in the scrolling middle. Escape, Tab, modifiers, Control C and Paste stay available.",
    aliases: "phone keyboard accessory special keys symbols pipe tilde slash",
    shown: |d| d.phone.is_some(),
    managed: never,
    row: Row::Switch {
        key: "set-accessory-symbols",
        on: |d| d.settings.accessory_symbols,
        press: Desk::toggle_accessory_symbols,
    },
};

pub(super) const ACCESSORY_NAVIGATION: Spec = Spec {
    category: Category::Terminal,
    title: "Navigation keys in the key bar",
    detail: |_| "Show individual arrows, Home, End, Page Up and Page Down in the scrolling middle. The draggable arrow pad stays available either way.",
    aliases: "phone keyboard accessory special keys home end page up down arrows",
    shown: |d| d.phone.is_some(),
    managed: never,
    row: Row::Switch {
        key: "set-accessory-navigation",
        on: |d| d.settings.accessory_navigation,
        press: Desk::toggle_accessory_navigation,
    },
};

pub(super) const SESSION_ACTIONS: Spec = Spec {
    category: Category::Appearance,
    title: "Always show session actions",
    detail: session_actions_detail,
    aliases: "sessions panes add new close hover sidebar buttons",
    shown: always,
    managed: never,
    row: Row::Switch {
        key: "set-session-actions",
        on: |d| d.settings.session_actions,
        press: Desk::toggle_session_actions,
    },
};

pub(super) const SESSION_INDICATORS: Spec = Spec {
    category: Category::Appearance,
    title: "Session indicators",
    detail: session_indicators_detail,
    aliases: "sessions indicators badges position count status",
    shown: always,
    managed: never,
    row: Row::Switch {
        key: "set-session-indicators",
        on: |d| d.settings.session_indicators,
        press: Desk::toggle_session_indicators,
    },
};

const fn session_actions_detail(desk: &Desk) -> &'static str {
    if desk.phone.is_some() {
        "Keep New pane beside each session. Turn off for quieter chrome; menus still offer every action."
    } else {
        "Keep New pane and Close session visible in the sidebar. Turn off to show them on hover; menus still offer every action."
    }
}

const fn session_indicators_detail(desk: &Desk) -> &'static str {
    if desk.phone.is_some() {
        "Show the current session's position. Attention and current-pane marks always stay visible."
    } else {
        "Show pane counts in session headings. Attention and current-pane marks always stay visible."
    }
}
