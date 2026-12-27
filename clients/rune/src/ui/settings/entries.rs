//! The searchable inventory is the inventory we render: no fake preferences.

use crate::ui::tokens::layout::SETTINGS_LINK as GEOMETRY;

use phux_config_core::labs::{LABS, Lab};
use rune::{El, el, text};

use super::super::{ListRow, Rhythm, updates};
use super::controls;
use crate::desk::{Desk, SettingsCategory as Category};
use crate::ui::tokens::{Paint, Tokens};

mod choice;
mod chrome;
mod closing;
mod developer;
mod ergonomics;
mod ground;
use chrome::{FOLDED_TABS, HOVER_PEEK, HOVER_TOOLBAR, NOTICE_CORNER, TAB_PREVIEWS};
use ground::{GROUND, GROUND_PICTURE};
mod keyboard;
mod mac;
mod palette;
mod pointer;
mod reading;
mod search;
mod terminal;
mod theme;
use choice::{Choice, DENSITY, FONT, FONT_FEATURES, SCHEME};
use closing::{LAST_TAB, UNDO_CLOSE};
use developer::{diagnostics, lab_detail, lab_toggle};
use ergonomics::{
    ACCESSORY_NAVIGATION, ACCESSORY_SYMBOLS, GLASS, MOTION, PIN_ARROWS, SESSION_ACTIONS,
    SESSION_INDICATORS, SQUARE_CORNERS,
};
use mac::{LOGIN_ITEM, MENU_BAR_ICON, PERMISSIONS, QUICK_PRIVATE, SECURE_INPUT};
pub(crate) use palette::{palette_aliases, palette_items, palette_run};
use pointer::{SMOOTH_SCROLL, TRACKPAD_GESTURES, WHEEL_ARROWS};
use reading::READ_OUTPUT;
use terminal::{
    CONTRAST, CURSOR, CURSOR_BLINK, CURSOR_ROUNDED, CURSOR_SMOOTH, CURSOR_THICKNESS, DISPLAY_P3,
    EXTENDED_PALETTE, FONT_WEIGHT, LINE_HEIGHT, PADDING, TERMINAL_PREVIEW,
};
use theme::THEME;

/// One Settings row, whole: where it lives, what it says, what search
/// finds it by, when it shows, and what it is. The inventory is a table of
/// these, so a row is added or changed in one place.
pub(super) struct Spec {
    category: Category,
    title: &'static str,
    detail: fn(&Desk) -> &'static str,
    /// More words search finds the row by.
    aliases: &'static str,
    /// Whether this window has the row at all.
    shown: fn(&Desk) -> bool,
    /// Whether `config.toml` sets it, which the row then says instead of
    /// its detail.
    managed: fn(&Desk) -> bool,
    row: Row,
}

/// What a row is.
enum Row {
    /// A switch: its key, whether it is on, and what flips it.
    Switch {
        key: &'static str,
        on: fn(&Desk) -> bool,
        press: fn(&mut Desk),
    },
    /// A row that opens something (with a chevron) or acts in place
    /// (without): its key, its value and its press.
    Link {
        key: &'static str,
        value: fn(&Desk) -> String,
        press: fn(&mut Desk),
        opens: bool,
    },
    /// A row that picks one of a few values from a pop-up menu.
    Choice(Choice),
    /// A row drawn its own way, and the value search reads in it.
    Own {
        value: fn(&Desk) -> String,
        view: fn(&Spec, &Desk, &Tokens) -> El,
    },
}

const fn always(_: &Desk) -> bool {
    true
}

const fn never(_: &Desk) -> bool {
    false
}

fn on_off(on: bool) -> String {
    if on { "On" } else { "Off" }.to_owned()
}

/// A phone doesn't pair a phone, and has no toolbar to hide or ⌘C to copy with.
const fn desktop_only(desk: &Desk) -> bool {
    desk.phone.is_none()
}

/// Only a window with a quick terminal sets one up.
const fn quick(desk: &Desk) -> bool {
    desk.quick_chord.available()
}

fn theme_name(desk: &Desk) -> String {
    desk.settings.theme.map_or("System", |t| t.name).to_owned()
}

fn font_size(desk: &Desk) -> String {
    format!("{:.0} pt", desk.settings.font_size)
}

const SYSTEM_ACCENT: Spec = Spec {
    category: Category::Appearance,
    title: "Use the system accent colour",
    detail: |_| "Buttons, switches and focus rings take the accent colour picked in System Settings.",
    aliases: "accent color colour highlight tint macos",
    shown: |d| cfg!(target_os = "macos") && desktop_only(d),
    managed: |d| d.file.system_accent.is_some(),
    row: Row::Switch {
        key: "set-system-accent",
        on: |d| d.settings.system_accent,
        press: Desk::toggle_system_accent,
    },
};

const INTERFACE_SIZE: Spec = Spec {
    category: Category::Appearance,
    title: "Interface size",
    detail: |_| {
        "The sidebar, tabs, palette and Settings from 80% to 200%. Pane text keeps \
         its own size."
    },
    aliases: "ui scale zoom bigger larger sidebar accessibility",
    shown: desktop_only,
    managed: never,
    row: Row::Own {
        value: |d| format!("{}%", d.settings.interface_size),
        view: |spec, d, t| controls::interface_size(d, t, spec.shown_detail(d)),
    },
};

const TEXT_SIZE: Spec = Spec {
    category: Category::Terminal,
    title: "Text size",
    detail: |_| "Terminal text from 8 to 32 points.",
    aliases: "font zoom typography",
    shown: always,
    managed: never,
    row: Row::Own {
        value: font_size,
        view: |spec, d, t| controls::text_size(d, t, spec.shown_detail(d)),
    },
};

const COPY_SELECT: Spec = Spec {
    category: Category::Terminal,
    title: "Copy on select",
    detail: |_| "Finishing a selection puts it on the clipboard.",
    aliases: "clipboard selection",
    // A phone has no ⌘C: lifting a hold always copies what it selected.
    shown: desktop_only,
    managed: |d| d.file.copy_on_select.is_some(),
    row: Row::Switch {
        key: "set-copy-select",
        on: |d| d.settings.copy_on_select,
        press: Desk::toggle_copy_on_select,
    },
};

const CONFIRM_CLOSE: Spec = Spec {
    category: Category::Terminal,
    title: "Confirm before closing",
    detail: |_| {
        "Ask before closing a pane or tab that's still running something. Until you \
         choose, only a pane an agent runs in asks."
    },
    aliases: "confirmation closing safety",
    shown: always,
    managed: |d| d.file.confirm_close.is_some(),
    row: Row::Switch {
        key: "set-confirm-close",
        on: |d| d.settings.confirm_close,
        press: Desk::toggle_confirm_close,
    },
};

const OPTION_META: Spec = Spec {
    category: Category::Terminal,
    title: "Option as Meta",
    detail: |_| {
        "The Option keys chosen send Esc-prefixed keys; the others type å and ∑. \
         Left only keeps the right Option for your layout's characters."
    },
    aliases: "alt keyboard escape left right",
    // Only a Mac has an Option key to give.
    shown: |_| cfg!(target_os = "macos"),
    managed: |d| d.file.option_as_meta.is_some(),
    row: Row::Choice(choice::OPTION_META_CHOICE),
};

const QUICK_ALIASES: &str = "global hotkey shortcut drop down dropdown panel quake visor";

const QUICK_TERMINAL: Spec = Spec {
    category: Category::Terminal,
    title: "Quick terminal",
    detail: |_| {
        "A shortcut drops the quick terminal over any app, holding its session on this \
         computer. It works in every app, so it's off until you turn it on."
    },
    aliases: QUICK_ALIASES,
    shown: quick,
    managed: |d| d.file.quick_terminal.is_some(),
    row: Row::Switch {
        key: "set-quick-terminal",
        on: |d| d.quick_chord.on,
        press: Desk::toggle_quick_terminal,
    },
};

const QUICK_CHORD: Spec = Spec {
    category: Category::Terminal,
    title: "Quick terminal shortcut",
    detail: |_| "Click, then press the keys. Escape cancels; Backspace turns it off.",
    aliases: QUICK_ALIASES,
    shown: quick,
    managed: |d| d.file.quick_terminal.is_some(),
    row: Row::Own {
        value: |d| d.quick_chord.recorder.keycaps().concat(),
        view: |spec, d, t| controls::shortcut(d, spec.title, spec.shown_detail(d), t),
    },
};

const NOTIFICATIONS: Spec = Spec {
    category: Category::Notifications,
    title: "Notifications",
    detail: |_| {
        crate::alerts::notifications_detail(crate::alerts::available(), cfg!(target_os = "macos"))
    },
    aliases: "alerts bell",
    // The phone app can't post any, so it offers no switch for them.
    shown: |d| d.native.is_none() || crate::alerts::available(),
    managed: |d| d.file.notifications.is_some(),
    row: Row::Switch {
        key: "set-notifications",
        on: |d| d.settings.notifications,
        press: Desk::toggle_notifications,
    },
};

const ALERT_FOCUSED: Spec = Spec {
    category: Category::Notifications,
    title: "Alert for the focused pane",
    detail: |_| {
        "Notify even when the pane is on screen in front of you — useful when you look at \
         another display."
    },
    aliases: "alerts notifications focused visible on screen suppress-focused display monitor",
    shown: |d| (NOTIFICATIONS.shown)(d),
    managed: |d| d.inbox.alerts.policy.focus_from_file,
    row: Row::Switch {
        key: "set-alert-focused",
        on: |d| d.settings.alert_focused,
        press: Desk::toggle_alert_focused,
    },
};

/// Where the phone can't post banners, it says so and what shows instead,
/// rather than offering a switch that would promise them.
const PHONE_BANNERS: Spec = Spec {
    category: Category::Notifications,
    title: "Banners",
    detail: |_| {
        "phux can't send banners to this phone yet. While it's in the background, the \
         Lock Screen and Dynamic Island show agents that need you; Sessions lists them."
    },
    aliases: "alerts bell notifications push banner lock screen live activity island",
    shown: |d| !(NOTIFICATIONS.shown)(d),
    managed: never,
    row: Row::Own {
        value: |_| NOT_YET.to_owned(),
        view: |spec, d, t| {
            let row = spec.link_row("phone-banners", NOT_YET, d, t);
            row.build(t).a11y_value(NOT_YET)
        },
    },
};

const NOT_YET: &str = "Not yet";

const HOSTS: Spec = Spec {
    category: Category::RemoteHosts,
    title: "Hosts",
    detail: |_| "Add a host over SSH, or switch to one you have.",
    aliases: "remote ssh connection",
    shown: always,
    managed: never,
    row: Row::Link {
        key: "settings-machines",
        value: |d| d.machines.label().to_owned(),
        press: Desk::toggle_machines,
        opens: true,
    },
};

const PAIR_PHONE: Spec = Spec {
    category: Category::RemoteHosts,
    title: "Pair a phone",
    detail: |_| super::super::pair::DETAIL,
    aliases: "mobile iphone android qr code scan link devices revoke tailnet",
    shown: desktop_only,
    managed: never,
    row: Row::Own {
        value: |d| match &d.settings_ui.pairing.devices {
            Some(Ok(devices)) => format!("{} paired", devices.len()),
            _ => String::new(),
        },
        view: |_, d, t| super::super::pair::panel(d, t, true),
    },
};

const DEVELOPER_MODE: Spec = Spec {
    category: Category::Developer,
    title: "Developer mode",
    detail: |_| {
        "Tools for people working on phux: a performance overlay over the panes, \
         and Copy Settings as TOML and Galaxy in the menus. Also applies to the phux \
         command line."
    },
    aliases: "debug performance overlay perf observability advanced",
    shown: always,
    managed: never,
    row: Row::Switch {
        key: "set-developer-mode",
        on: |d| d.developer_mode,
        press: Desk::toggle_developer_mode,
    },
};

const DIAGNOSTICS: Spec = Spec {
    category: Category::Developer,
    title: "Copy diagnostics",
    detail: |_| "Copy local logs and app state. Nothing is sent anywhere.",
    aliases: "logs debug troubleshooting",
    shown: always,
    managed: never,
    row: Row::Own {
        value: |_| "Local only".to_owned(),
        view: diagnostics,
    },
};

const GET_STARTED: Spec = Spec {
    category: Category::About,
    title: "Get started",
    detail: |_| crate::onboarding::PROMISE.get_started,
    aliases: if crate::onboarding::PERMISSIONS {
        "onboarding welcome setup skill permissions migrate import"
    } else {
        "onboarding welcome setup skill migrate import"
    },
    shown: always,
    managed: never,
    row: Row::Link {
        key: "settings-get-started",
        value: |_| String::new(),
        press: Desk::open_onboarding,
        opens: true,
    },
};

const UPDATES: Spec = Spec {
    category: Category::About,
    title: "Updates",
    detail: |_| {
        "App version, Check now, Check automatically, Update phux with the app, phux \
         release channel: Follow installed, Stable or Next, local installation, package \
         manager, server and protocol compatibility."
    },
    aliases: "upgrade version automatic release channel stable next preview install",
    shown: always,
    managed: never,
    row: Row::Own {
        value: |d| {
            format!(
                "{} automatic {} manage phux {} channel {}",
                crate::updates::VERSION,
                on_off(d.updater.automatic),
                on_off(d.updater.manage_phux),
                d.updater.phux_channel.map_or("installed", |c| c.as_str())
            )
        },
        view: |_, d, t| {
            el().w_full()
                .padding(t.space.s4)
                .child(updates::settings(d, t))
        },
    },
};

/// Keep desktop headings with their rows so a platform hiding the first
/// setting in a group never hides its heading or leaves an empty section.
static GROUPS: &[(Option<&str>, &[&Spec])] = &[
    (
        None,
        &[
            &THEME,
            &choice::PHONE_STYLE,
            &SCHEME,
            &SYSTEM_ACCENT,
            &GLASS,
        ],
    ),
    (
        Some("Window and tabs"),
        &[
            &HOVER_TOOLBAR,
            &FOLDED_TABS,
            &DENSITY,
            &MOTION,
            &GROUND,
            &GROUND_PICTURE,
            &NOTICE_CORNER,
            &HOVER_PEEK,
            &TAB_PREVIEWS,
        ],
    ),
    (
        Some("Sidebar and interface size"),
        &[
            &SESSION_ACTIONS,
            &SESSION_INDICATORS,
            &SQUARE_CORNERS,
            &INTERFACE_SIZE,
        ],
    ),
    (
        None,
        &[
            &TERMINAL_PREVIEW,
            &TEXT_SIZE,
            &FONT,
            &FONT_WEIGHT,
            &FONT_FEATURES,
            &LINE_HEIGHT,
        ],
    ),
    (
        Some("Colours and contrast"),
        &[&CONTRAST, &EXTENDED_PALETTE, &PADDING],
    ),
    (
        Some("Cursor and display"),
        &[
            &CURSOR,
            &CURSOR_BLINK,
            &CURSOR_THICKNESS,
            &CURSOR_ROUNDED,
            &CURSOR_SMOOTH,
            &DISPLAY_P3,
        ],
    ),
    (
        Some("Selection and closing"),
        &[&COPY_SELECT, &CONFIRM_CLOSE, &UNDO_CLOSE, &LAST_TAB],
    ),
    (
        Some("Keyboard and scrolling"),
        &[
            &OPTION_META,
            &SECURE_INPUT,
            &WHEEL_ARROWS,
            &SMOOTH_SCROLL,
            &TRACKPAD_GESTURES,
            &PIN_ARROWS,
            &ACCESSORY_SYMBOLS,
            &ACCESSORY_NAVIGATION,
        ],
    ),
    (
        Some("Quick terminal access"),
        &[&QUICK_TERMINAL, &QUICK_CHORD, &QUICK_PRIVATE],
    ),
    (
        None,
        &[
            &NOTIFICATIONS,
            &ALERT_FOCUSED,
            &PHONE_BANNERS,
            &MENU_BAR_ICON,
            &LOGIN_ITEM,
            &READ_OUTPUT,
        ],
    ),
    (None, &[&HOSTS, &PAIR_PHONE]),
    (None, &[&DEVELOPER_MODE, &DIAGNOSTICS]),
    (None, &[&GET_STARTED, &PERMISSIONS, &UPDATES]),
];

fn grouped_specs() -> impl Iterator<Item = (&'static Spec, Option<&'static str>)> {
    GROUPS
        .iter()
        .flat_map(|&(title, rows)| rows.iter().map(move |&row| (row, title)))
}

impl Spec {
    /// What the row says under its title: its detail, or that the file
    /// sets it.
    fn shown_detail(&self, desk: &Desk) -> &'static str {
        if (self.managed)(desk) {
            "Set in config.toml"
        } else {
            (self.detail)(desk)
        }
    }

    fn value(&self, desk: &Desk) -> String {
        match &self.row {
            Row::Switch { on, .. } => on_off(on(desk)),
            Row::Link { value, .. } | Row::Own { value, .. } => value(desk),
            Row::Choice(choice) => (choice.value)(desk),
        }
    }

    fn view(&self, desk: &Desk, t: &Tokens) -> El {
        match self.row {
            Row::Switch { key, on, press } => {
                let toggle = controls::Toggle {
                    key,
                    title: self.title,
                    detail: self.shown_detail(desk),
                    on: on(desk),
                    press,
                    enabled: true,
                };
                controls::toggle(toggle, t)
            }
            Row::Link {
                key,
                value,
                press,
                opens,
            } => self.link(key, value(desk), press, opens, desk, t),
            Row::Choice(choice) => choice.view(self, desk, t),
            Row::Own { view, .. } => view(self, desk, t),
        }
    }

    fn link(
        &self,
        key: &'static str,
        value: String,
        press: fn(&mut Desk),
        opens: bool,
        desk: &Desk,
        t: &Tokens,
    ) -> El {
        let row = self.link_row(key, &value, desk, t);
        let row = if opens { row.disclosure() } else { row };
        let row = row.on_press(press).build(t);
        if value.is_empty() {
            row
        } else {
            row.a11y_value(value)
        }
    }

    /// A link's row before its press: the title, the detail and the value.
    fn link_row(&self, key: &'static str, value: &str, desk: &Desk, t: &Tokens) -> ListRow {
        let detail = self.shown_detail(desk);
        let phone = t.touch();
        // A phone sets the value beside the title, wrapping under it; a
        // desktop sets it on the trailing edge, before the chevron.
        let row = ListRow::new(key, self.title, Rhythm::form(phone)).detail(detail, t);
        let row = if value.is_empty() {
            row
        } else if phone {
            row.aside(
                text(value.to_owned())
                    .font(super::secondary(t))
                    .color(t.roles.text.dim.paint())
                    .max_w(GEOMETRY.phone_value_max * t.type_scale)
                    .wrap_anywhere(),
            )
        } else {
            row.trailing(
                text(value.to_owned())
                    .font(super::secondary(t))
                    .color(t.roles.text.dim.paint())
                    .max_w(GEOMETRY.value_max)
                    .truncate()
                    .a11y_hidden(),
            )
        };
        row.description(detail)
    }
}

/// A row as Settings lists it: one from the table, or one per lab.
#[derive(Clone, Copy)]
pub(super) enum Entry {
    Fixed(&'static Spec, Option<&'static str>),
    /// One row per `[labs]` flag.
    Lab(&'static Lab),
    /// One row per command, to record its shortcut.
    Key(crate::keys::Shortcut),
}

impl Entry {
    fn for_category(desk: &Desk, category: Category) -> Vec<Self> {
        let mut rows: Vec<_> = grouped_specs()
            .filter(|(spec, _)| spec.category == category && (spec.shown)(desk))
            .map(|(spec, title)| Self::Fixed(spec, title))
            .collect();
        match category {
            Category::Labs => rows.extend(LABS.iter().map(Self::Lab)),
            Category::Keyboard if desk.phone.is_none() => {
                rows.extend(keyboard::commands().map(Self::Key));
            }
            _ => {}
        }
        rows
    }

    pub(super) const fn group(self) -> Option<&'static str> {
        match self {
            Self::Fixed(_, title) => title,
            Self::Lab(_) | Self::Key(_) => None,
        }
    }

    pub(super) fn view(self, desk: &Desk, t: &Tokens) -> El {
        match self {
            Self::Fixed(spec, _) => spec.view(desk, t),
            Self::Lab(lab) => lab_toggle(lab, desk, t),
            Self::Key(action) => keyboard::key_row(action, desk, t),
        }
    }
}

mod categories;
pub(super) use categories::{category_value, matching};
