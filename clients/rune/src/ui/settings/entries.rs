//! The searchable inventory is the inventory we render: no fake preferences.

use crate::ui::tokens::layout::SETTINGS_LINK as GEOMETRY;

use phux_config_core::labs::{LABS, Lab, PLUGIN_UI};
use rune::{El, el, text};

use super::super::about::about;
use super::super::{ListRow, Rhythm};
use super::controls;
use crate::desk::{Desk, SettingsCategory as Category};
use crate::ui::tokens::{Paint, Tokens};

mod choice;
mod closing;
mod developer;
mod ergonomics;
mod pointer;
mod reading;
mod search;
mod terminal;
mod theme;
use choice::{Choice, FONT, FONT_FEATURES, SCHEME};
use closing::{LAST_TAB, UNDO_CLOSE};
use developer::{diagnostics, lab_detail, lab_toggle};
use ergonomics::{
    ACCESSORY_NAVIGATION, ACCESSORY_SYMBOLS, MOTION, PIN_ARROWS, SESSION_ACTIONS,
    SESSION_INDICATORS, SQUARE_CORNERS,
};
use pointer::{SMOOTH_SCROLL, WHEEL_ARROWS};
use reading::READ_OUTPUT;
use terminal::{
    CONTRAST, CURSOR, CURSOR_BLINK, CURSOR_ROUNDED, CURSOR_SMOOTH, CURSOR_THICKNESS,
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

fn theme_name(desk: &Desk) -> String {
    desk.settings.theme.map_or("System", |t| t.name).to_owned()
}

fn font_size(desk: &Desk) -> String {
    format!("{:.0} pt", desk.settings.font_size)
}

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

const NOTIFICATIONS: Spec = Spec {
    category: Category::Notifications,
    title: "Notifications",
    detail: |_| crate::alerts::notifications_detail(crate::alerts::available()),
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

const ABOUT: Spec = Spec {
    category: Category::About,
    title: "About",
    detail: |_| "The app's version, this device and the computer's phux.",
    aliases: "version update what's new release notes",
    shown: always,
    managed: never,
    row: Row::Own {
        value: |d| super::super::version_lines(d).join(" "),
        view: |_, d, t| el().w_full().padding(t.space.s4).child(about(d, t)),
    },
};

/// Keep headings with their rows so a platform hiding the first
/// setting in a group never hides its heading or leaves an empty section.
static GROUPS: &[(Option<&str>, &[&Spec])] = &[
    (None, &[&THEME, &choice::PHONE_STYLE, &SCHEME]),
    (Some("Window and tabs"), &[&MOTION]),
    (
        Some("Sidebar and interface size"),
        &[&SESSION_ACTIONS, &SESSION_INDICATORS, &SQUARE_CORNERS],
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
        ],
    ),
    (
        Some("Selection and closing"),
        &[&CONFIRM_CLOSE, &UNDO_CLOSE, &LAST_TAB],
    ),
    (
        Some("Keyboard and scrolling"),
        &[
            &WHEEL_ARROWS,
            &SMOOTH_SCROLL,
            &PIN_ARROWS,
            &ACCESSORY_SYMBOLS,
            &ACCESSORY_NAVIGATION,
        ],
    ),
    (
        None,
        &[&NOTIFICATIONS, &ALERT_FOCUSED, &PHONE_BANNERS, &READ_OUTPUT],
    ),
    (None, &[&HOSTS]),
    (None, &[&DEVELOPER_MODE, &DIAGNOSTICS]),
    (None, &[&ABOUT]),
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

/// The labs a phone offers: it runs no plugin scripts.
fn labs() -> impl Iterator<Item = &'static Lab> {
    LABS.iter().filter(|lab| lab.id != PLUGIN_UI)
}

/// A row as Settings lists it: one from the table, or one per lab.
#[derive(Clone, Copy)]
pub(super) enum Entry {
    Fixed(&'static Spec, Option<&'static str>),
    /// One row per `[labs]` flag.
    Lab(&'static Lab),
}

impl Entry {
    fn for_category(desk: &Desk, category: Category) -> Vec<Self> {
        let mut rows: Vec<_> = grouped_specs()
            .filter(|(spec, _)| spec.category == category && (spec.shown)(desk))
            .map(|(spec, title)| Self::Fixed(spec, title))
            .collect();
        if category == Category::Labs {
            rows.extend(labs().map(Self::Lab));
        }
        rows
    }

    pub(super) const fn group(self) -> Option<&'static str> {
        match self {
            Self::Fixed(_, title) => title,
            Self::Lab(_) => None,
        }
    }

    pub(super) fn view(self, desk: &Desk, t: &Tokens) -> El {
        match self {
            Self::Fixed(spec, _) => spec.view(desk, t),
            Self::Lab(lab) => lab_toggle(lab, desk, t),
        }
    }
}

mod categories;
pub(super) use categories::{category_value, matching};
