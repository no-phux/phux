//! The Mac's own rows: the quick terminal kept out of captures, secure
//! keyboard entry at password prompts, the menu bar icon, and opening at
//! login.
use super::{Category, Desk, QUICK_ALIASES, Row, Spec, controls, desktop_only, never, quick};

/// The permissions sheet on its own: Get started's sibling.
pub(super) const PERMISSIONS: Spec = Spec {
    category: Category::About,
    title: "Permissions",
    detail: |_| {
        "Full Disk Access, Screen Recording and Accessibility for the shells and agents in \
         phux. Grant them in one pass."
    },
    aliases: "manage permissions privacy security system settings access grant",
    shown: |d| crate::onboarding::PERMISSIONS && desktop_only(d),
    managed: never,
    row: Row::Link {
        key: "settings-permissions",
        value: |_| String::new(),
        press: Desk::manage_permissions,
        opens: true,
    },
};

/// Only a Mac keeps windows out of captures and has a menu bar.
const fn mac(desk: &Desk) -> bool {
    cfg!(target_os = "macos") && desktop_only(desk)
}

pub(super) const QUICK_PRIVATE: Spec = Spec {
    category: Category::Terminal,
    title: "Hide the quick terminal from screen sharing",
    detail: |_| {
        "Screen sharing, recordings and screenshots leave it out, so what you type there stays \
         off a shared screen."
    },
    aliases: QUICK_ALIASES,
    shown: |d| cfg!(target_os = "macos") && quick(d),
    managed: |d| d.file.quick_terminal_private.is_some(),
    row: Row::Switch {
        key: "set-quick-private",
        on: |d| d.settings.mac.quick_terminal_private,
        press: Desk::toggle_quick_terminal_private,
    },
};

pub(super) const SECURE_INPUT: Spec = Spec {
    category: Category::Terminal,
    title: "Secure keyboard entry at password prompts",
    detail: |_| {
        "While a password prompt such as sudo's waits in the pane in front, other apps can't \
         read what you type. A lock shows on the pane meanwhile."
    },
    aliases: "secure input keyboard password sudo ssh keylogger privacy",
    shown: mac,
    managed: |d| d.file.secure_input.is_some(),
    row: Row::Switch {
        key: "set-secure-input",
        on: |d| d.settings.mac.secure_input,
        press: Desk::toggle_secure_input,
    },
};

pub(super) const MENU_BAR_ICON: Spec = Spec {
    category: Category::Notifications,
    title: "Show in menu bar",
    detail: |_| {
        "An icon in the menu bar counts the agents waiting on you, with a menu of them and \
         your sessions, even while this window is closed."
    },
    aliases: "status item tray menubar extra icon count waiting",
    shown: mac,
    managed: |d| d.file.menu_bar_icon.is_some(),
    row: Row::Switch {
        key: "set-menu-bar-icon",
        on: |d| d.settings.mac.menu_bar_icon,
        press: Desk::toggle_menu_bar_icon,
    },
};

pub(super) const LOGIN_ITEM: Spec = Spec {
    category: Category::Notifications,
    title: "Open at login",
    detail: |d| crate::desk::login_detail(d.settings_ui.login.status),
    aliases: "login item startup launch boot start automatically",
    shown: mac,
    managed: never,
    // The system owns it: the switch shows what it says, and can be
    // pressed only where it can change anything.
    row: Row::Own {
        value: |d| {
            let on = d
                .settings_ui
                .login
                .status
                .is_some_and(rune::LoginItemStatus::is_enabled);
            super::on_off(on)
        },
        view: |spec, d, t| {
            let status = d.settings_ui.login.status;
            controls::toggle(
                controls::Toggle {
                    key: "set-login-item",
                    title: spec.title,
                    detail: (spec.detail)(d),
                    on: status.is_some_and(rune::LoginItemStatus::is_enabled),
                    press: Desk::toggle_login_item,
                    enabled: crate::desk::login_can_change(status),
                },
                t,
            )
        },
    },
};
