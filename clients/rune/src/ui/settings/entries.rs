//! The searchable inventory is the inventory we render: no fake preferences.

use crate::ui::tokens::layout::SETTINGS_LINK as GEOMETRY;
use phux_config_core::labs::{LABS, Lab};
use phux_config_core::rune::TitleBar;
use rune::{El, el, text};

use super::super::{ListRow, Rhythm, updates};
use super::controls;
use crate::desk::{Desk, SettingsCategory as Category};
use crate::ui::tokens::{Paint, Tokens};

mod choice;
mod closing;
mod developer;
mod ergonomics;
mod keyboard;
mod mac;
mod pointer;
mod reading;
mod terminal;
mod theme;
use choice::{Choice, DENSITY, FONT, FONT_FEATURES};
use closing::{LAST_TAB, UNDO_CLOSE};
use developer::{diagnostics, lab_detail, lab_toggle};
use ergonomics::{
    ACCESSORY_NAVIGATION, ACCESSORY_SYMBOLS, GLASS, MOTION, PIN_ARROWS, SESSION_ACTIONS,
    SESSION_INDICATORS, SQUARE_CORNERS,
};
use mac::{LOGIN_ITEM, MENU_BAR_ICON, QUICK_PRIVATE, SECURE_INPUT};
use pointer::{SMOOTH_SCROLL, TRACKPAD_GESTURES, WHEEL_ARROWS};
use reading::READ_OUTPUT;
use terminal::{
    CONTRAST, CURSOR, CURSOR_BLINK, DISPLAY_P3, EXTENDED_PALETTE, FONT_WEIGHT, LINE_HEIGHT, PADDING,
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

/// A phone doesn't pair a phone, and has no toolbar to hide.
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

const HOVER_TOOLBAR: Spec = Spec {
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

const INTERFACE_SIZE: Spec = Spec {
    category: Category::Appearance,
    title: "Interface size",
    detail: |_| {
        "The sidebar, tabs, palette and Settings from 80% to 200%. Pane text keeps \
         its own size."
    },
    aliases: "ui scale zoom bigger larger sidebar accessibility",
    shown: always,
    managed: never,
    row: Row::Own {
        value: |d| format!("{}%", d.settings.interface_size),
        view: |_, d, t| controls::interface_size(d, t),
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
        view: |_, d, t| controls::text_size(d, t),
    },
};

const COPY_SELECT: Spec = Spec {
    category: Category::Terminal,
    title: "Copy on select",
    detail: |_| "Finishing a selection puts it on the clipboard.",
    aliases: "clipboard selection",
    shown: always,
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
    detail: |_| "Option sends Esc-prefixed keys instead of typing å and ∑.",
    aliases: "alt keyboard escape",
    // Only a Mac has an Option key to give.
    shown: |_| cfg!(target_os = "macos"),
    managed: |d| d.file.option_as_meta.is_some(),
    row: Row::Switch {
        key: "set-option-meta",
        on: |d| d.settings.option_as_meta,
        press: Desk::toggle_option_as_meta,
    },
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
        "Phux Rune version, Check now, Check automatically, Update phux with Phux Rune, phux \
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

/// Every fixed row, in the order Settings shows them.
static SPECS: [&Spec; 46] = [
    &THEME,
    &SYSTEM_ACCENT,
    &GLASS,
    &HOVER_TOOLBAR,
    &DENSITY,
    &MOTION,
    &SESSION_ACTIONS,
    &SESSION_INDICATORS,
    &SQUARE_CORNERS,
    &INTERFACE_SIZE,
    &TEXT_SIZE,
    &FONT,
    &FONT_WEIGHT,
    &FONT_FEATURES,
    &LINE_HEIGHT,
    &CONTRAST,
    &EXTENDED_PALETTE,
    &PADDING,
    &CURSOR,
    &CURSOR_BLINK,
    &DISPLAY_P3,
    &COPY_SELECT,
    &CONFIRM_CLOSE,
    &UNDO_CLOSE,
    &LAST_TAB,
    &OPTION_META,
    &SECURE_INPUT,
    &WHEEL_ARROWS,
    &SMOOTH_SCROLL,
    &TRACKPAD_GESTURES,
    &PIN_ARROWS,
    &ACCESSORY_SYMBOLS,
    &ACCESSORY_NAVIGATION,
    &QUICK_TERMINAL,
    &QUICK_CHORD,
    &QUICK_PRIVATE,
    &NOTIFICATIONS,
    &MENU_BAR_ICON,
    &LOGIN_ITEM,
    &READ_OUTPUT,
    &HOSTS,
    &PAIR_PHONE,
    &DEVELOPER_MODE,
    &DIAGNOSTICS,
    &GET_STARTED,
    &UPDATES,
];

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
        row.on_press(press).build(t).a11y_value(value)
    }

    /// A link's row before its press: the title, the detail and the value.
    fn link_row(&self, key: &'static str, value: &str, desk: &Desk, t: &Tokens) -> ListRow {
        let detail = (self.detail)(desk);
        let phone = t.touch();
        let shown = text(value.to_owned())
            .font(super::secondary(t))
            .color(t.roles.text.dim.paint());
        // A phone sets the value beside the title, wrapping under it; a
        // desktop sets it on the trailing edge, before the chevron.
        let row = ListRow::new(key, self.title, Rhythm::form(phone)).detail(detail, t);
        let row = if phone {
            row.aside(
                shown
                    .max_w(GEOMETRY.phone_value_max * t.type_scale)
                    .wrap_anywhere(),
            )
        } else {
            row.trailing(shown.max_w(GEOMETRY.value_max).truncate().a11y_hidden())
        };
        row.description(detail)
    }
}

/// A palette row for every setting this window has, its value beside it.
/// A switch or a value stepped in place changes from the palette; a
/// setting with more to choose (a menu, a stepper) opens Settings at it.
pub(crate) fn palette_items(desk: &Desk) -> Vec<crate::palette::Item> {
    let shown = SPECS.iter().filter(|spec| (spec.shown)(desk));
    shown
        .filter(|spec| !matches!(spec.row, Row::Link { opens: true, .. }))
        .map(|spec| {
            let value = spec.value(desk);
            let detail = match spec.row {
                _ if (spec.managed)(desk) => "Set in config.toml".to_owned(),
                Row::Switch { on, .. } if on(desk) => "On \u{2713} \u{b7} Return turns it off".to_owned(),
                Row::Switch { .. } => "Off \u{b7} Return turns it on".to_owned(),
                Row::Link { .. } => format!("{value} \u{b7} Return changes it"),
                Row::Choice(_) | Row::Own { .. } => format!("{value} \u{2026}"),
            };
            crate::palette::Item {
                title: spec.title.to_owned(),
                detail,
                kind: "setting",
                target: crate::palette::Target::Setting(spec.title),
            }
        })
        .collect()
}

/// Run the palette row of the setting titled `title`.
pub(crate) fn palette_run(desk: &mut Desk, title: &str) {
    let Some(spec) = SPECS.iter().find(|spec| spec.title == title) else {
        return;
    };
    match spec.row {
        Row::Switch { press, .. } | Row::Link { press, .. } if !(spec.managed)(desk) => {
            press(desk);
        }
        _ => {
            desk.settings_ui.query = rune::TextEdit::new(spec.title);
            desk.settings_ui.category = Some(spec.category);
            if !desk.settings_open {
                desk.toggle_settings();
            }
            desk.focus_settings_search();
        }
    }
}

/// A row as Settings lists it: one from the table, or one per lab.
#[derive(Clone, Copy)]
pub(super) enum Entry {
    Fixed(&'static Spec),
    /// One row per `[labs]` flag.
    Lab(&'static Lab),
    /// One row per command, to record its shortcut.
    Key(crate::keys::Shortcut),
}

impl Entry {
    /// Every row this window has: the fixed ones, then one per lab.
    fn every(desk: &Desk) -> impl Iterator<Item = Self> + '_ {
        let fixed = SPECS.iter().filter(move |spec| (spec.shown)(desk));
        (fixed.map(|spec| Self::Fixed(spec)))
            .chain(LABS.iter().map(Self::Lab))
            .chain(keyboard::commands(desk).map(Self::Key))
    }

    const fn category(self) -> Category {
        match self {
            Self::Fixed(spec) => spec.category,
            Self::Lab(_) => Category::Labs,
            Self::Key(_) => Category::Keyboard,
        }
    }

    fn matches(self, desk: &Desk, query: &str) -> bool {
        let (title, detail, value, aliases) = match self {
            Self::Fixed(spec) => (
                spec.title,
                (spec.detail)(desk),
                spec.value(desk),
                spec.aliases,
            ),
            Self::Lab(lab) => (
                lab.title,
                lab_detail(lab, desk),
                desk.lab_choice(lab)
                    .map_or_else(|| "Default".to_owned(), on_off),
                "labs feature flag experimental preview",
            ),
            Self::Key(action) => keyboard::searched(action, desk),
        };
        let category = self.category().name();
        let haystack = format!("{title} {detail} {category} {value} {aliases}").to_lowercase();
        query.split_whitespace().all(|word| haystack.contains(word))
    }

    pub(super) fn view(self, desk: &Desk, t: &Tokens) -> El {
        match self {
            Self::Fixed(spec) => spec.view(desk, t),
            Self::Lab(lab) => lab_toggle(lab, desk, t),
            Self::Key(action) => keyboard::key_row(action, desk, t),
        }
    }
}

pub(super) fn category_value(category: Category, desk: &Desk) -> String {
    match category {
        Category::Appearance => theme_name(desk),
        Category::Terminal => font_size(desk),
        Category::Keyboard => keyboard::value(desk),
        Category::Notifications if (NOTIFICATIONS.shown)(desk) => NOTIFICATIONS.value(desk),
        Category::Notifications => "In the app".to_owned(),
        Category::RemoteHosts => HOSTS.value(desk),
        Category::Developer => DEVELOPER_MODE.value(desk),
        Category::Labs => {
            let on = LABS.iter().filter(|lab| desk.lab_on(lab)).count();
            format!("{on} on")
        }
        Category::About => (desk.native.as_ref())
            .and_then(|native| native.app.clone())
            .unwrap_or_else(|| crate::updates::VERSION.to_owned()),
    }
}

pub(super) fn matching(desk: &Desk) -> Vec<(Category, Vec<Entry>)> {
    let query = desk.settings_ui.query.text.trim().to_lowercase();
    let chosen = desk.settings_ui.category.unwrap_or(Category::Appearance);
    Category::shown()
        .filter_map(|category| {
            if query.is_empty() && category != chosen {
                return None;
            }
            let entries: Vec<_> = Entry::every(desk)
                .filter(|entry| entry.category() == category)
                .filter(|entry| entry.matches(desk, &query))
                .collect();
            (!entries.is_empty()).then_some((category, entries))
        })
        .collect()
}
