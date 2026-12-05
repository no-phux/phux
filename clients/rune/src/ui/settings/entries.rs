//! The searchable inventory is the inventory we render: no fake preferences.

use crate::ui::tokens::layout::SETTINGS_LINK as GEOMETRY;
use phux_config_core::labs::{LABS, Lab};
use phux_config_core::rune::TitleBar;
use rune::{El, el, text};

use super::super::{ListRow, Rhythm, updates};
use super::controls;
use crate::desk::{Desk, SettingsCategory as Category};
use crate::ui::tokens::{Paint, Tokens};

mod developer;
mod ergonomics;
use developer::{diagnostics, lab_detail, lab_toggle};
use ergonomics::{
    ACCESSORY_NAVIGATION, ACCESSORY_SYMBOLS, GLASS, PIN_ARROWS, SESSION_ACTIONS,
    SESSION_INDICATORS, SQUARE_CORNERS,
};

/// One Settings row, whole: where it lives, what it says, what search
/// finds it by, when it shows, and what it is. The inventory is a table of
/// these, so a row is added or changed in one place.
pub(super) struct Spec {
    category: Category,
    title: &'static str,
    detail: fn() -> &'static str,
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
    /// A row that opens something (with a chevron) or cycles in place
    /// (without): its key, its value and its press.
    Link {
        key: &'static str,
        value: fn(&Desk) -> String,
        press: fn(&mut Desk),
        opens: bool,
    },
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

const THEME: Spec = Spec {
    category: Category::Appearance,
    title: "Theme",
    detail: || "System, built-in and local themes. Preview live, Return to keep, Escape to restore.",
    aliases: "colors colours appearance palette",
    shown: always,
    managed: never,
    row: Row::Own {
        value: theme_name,
        view: theme,
    },
};

/// The theme's row: a link to the themes.
fn theme(spec: &Spec, desk: &Desk, t: &Tokens) -> El {
    let value = theme_name(desk);
    let row = spec.link("settings-theme", value, Desk::settings_themes, true, t);
    // Back from the themes it opened, Settings hands the keyboard back here.
    if desk.settings_ui.back_from_themes {
        return row.autofocus();
    }
    row
}

const SYSTEM_ACCENT: Spec = Spec {
    category: Category::Appearance,
    title: "Use the system accent colour",
    detail: || "Buttons, switches and focus rings take the accent colour picked in System Settings.",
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
    detail: || {
        "Tabs and buttons hide until the pointer reaches the top edge, so the terminal fills \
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
    detail: || {
        "The sidebar, tabs, palette and Settings from 80% to 200%. The terminal's text keeps \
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

const DENSITY: Spec = Spec {
    category: Category::Appearance,
    title: "Density",
    detail: || {
        "Comfortable rows show where each terminal is; compact rows and pane headers are \
         tighter."
    },
    aliases: "compact comfortable spacing rows tight dense",
    shown: desktop_only,
    managed: never,
    // Density cycles in place, so it has nowhere to point.
    row: Row::Link {
        key: "settings-density",
        value: Desk::density_label,
        press: Desk::next_density,
        opens: false,
    },
};

const TEXT_SIZE: Spec = Spec {
    category: Category::Terminal,
    title: "Text size",
    detail: || "Terminal text from 8 to 32 points.",
    aliases: "font zoom typography",
    shown: always,
    managed: never,
    row: Row::Own {
        value: font_size,
        view: |_, d, t| controls::text_size(d, t),
    },
};

const FONT: Spec = Spec {
    category: Category::Terminal,
    title: "Font",
    detail: || "Terminal font. One that isn't installed shows the system's.",
    aliases: "typeface family monospace",
    shown: always,
    managed: never,
    // Font cycles in place, so it has nowhere to point.
    row: Row::Link {
        key: "settings-font",
        value: |d| match d.settings.font_family.as_str() {
            "" => "System".to_owned(),
            family => family.to_owned(),
        },
        press: Desk::next_font,
        opens: false,
    },
};

const FONT_FEATURES: Spec = Spec {
    category: Category::Terminal,
    title: "Font features",
    detail: || "OpenType features the terminal's font draws with, where it has them.",
    aliases: "opentype stylistic set slashed zero ss01 typography",
    shown: always,
    managed: never,
    row: Row::Link {
        key: "settings-font-features",
        value: |d| {
            (crate::grid::FONT_FEATURES.iter())
                .find(|(_, f)| *f == d.settings.font_features)
                .map_or("Default", |(name, _)| name)
                .to_owned()
        },
        press: Desk::next_font_features,
        opens: false,
    },
};

const COPY_SELECT: Spec = Spec {
    category: Category::Terminal,
    title: "Copy on select",
    detail: || "Finishing a selection puts it on the clipboard.",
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
    detail: || {
        "Ask before closing a terminal or tab that's still running something. Until you \
         choose, only a terminal an agent runs in asks."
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
    detail: || "Option sends Esc-prefixed keys instead of typing å and ∑.",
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

const WHEEL_ARROWS: Spec = Spec {
    category: Category::Terminal,
    title: "Scroll full-screen programs with arrows",
    detail: || {
        "Scrolling over a full-screen program that doesn't use the mouse sends Up and Down, \
         unless the program turned that off. Off, scrolling there does nothing, so it can't \
         recall old prompts in an agent's input."
    },
    aliases: "mouse wheel trackpad alternate scroll arrow keys history tui",
    shown: always,
    managed: |d| d.file.wheel_arrows.is_some(),
    row: Row::Switch {
        key: "set-wheel-arrows",
        on: |d| d.settings.wheel_arrows,
        press: Desk::toggle_wheel_arrows,
    },
};

const QUICK_ALIASES: &str = "global hotkey shortcut drop down dropdown panel quake visor";

const QUICK_TERMINAL: Spec = Spec {
    category: Category::Terminal,
    title: "Quick terminal",
    detail: || {
        "A shortcut drops a terminal over any app, holding the quick session on this \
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
    detail: || "Click, then press the keys. Escape cancels; Backspace turns it off.",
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
    detail: || {
        crate::alerts::notifications_detail(crate::alerts::available(), cfg!(target_os = "macos"))
    },
    aliases: "alerts bell",
    shown: always,
    managed: |d| d.file.notifications.is_some(),
    row: Row::Switch {
        key: "set-notifications",
        on: |d| d.settings.notifications,
        press: Desk::toggle_notifications,
    },
};

const HOSTS: Spec = Spec {
    category: Category::RemoteHosts,
    title: "Machines",
    detail: || "Connect to a remote host, add a machine or manage your existing machines.",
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
    detail: || super::super::pair::DETAIL,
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
    detail: || {
        "Observability for working on phux: draws the performance overlay over the \
         terminals. Saved to config.toml, so the terminal UI and phux config labs see it too."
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
    detail: || "Copy local logs and app state. Nothing is sent anywhere.",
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
    detail: || crate::onboarding::PROMISE.get_started,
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
    detail: || {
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
static SPECS: [&Spec; 28] = [
    &THEME,
    &SYSTEM_ACCENT,
    &GLASS,
    &HOVER_TOOLBAR,
    &DENSITY,
    &SESSION_ACTIONS,
    &SESSION_INDICATORS,
    &SQUARE_CORNERS,
    &INTERFACE_SIZE,
    &TEXT_SIZE,
    &FONT,
    &FONT_FEATURES,
    &COPY_SELECT,
    &CONFIRM_CLOSE,
    &OPTION_META,
    &WHEEL_ARROWS,
    &PIN_ARROWS,
    &ACCESSORY_SYMBOLS,
    &ACCESSORY_NAVIGATION,
    &QUICK_TERMINAL,
    &QUICK_CHORD,
    &NOTIFICATIONS,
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
            (self.detail)()
        }
    }

    fn value(&self, desk: &Desk) -> String {
        match &self.row {
            Row::Switch { on, .. } => on_off(on(desk)),
            Row::Link { value, .. } | Row::Own { value, .. } => value(desk),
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
            } => self.link(key, value(desk), press, opens, t),
            Row::Own { view, .. } => view(self, desk, t),
        }
    }

    fn link(
        &self,
        key: &'static str,
        value: String,
        press: fn(&mut Desk),
        opens: bool,
        t: &Tokens,
    ) -> El {
        let detail = (self.detail)();
        let phone = t.touch();
        let shown = text(value.clone())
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
        let row = if opens { row.disclosure() } else { row };
        row.description(detail)
            .on_press(press)
            .build(t)
            .a11y_value(value)
    }
}

/// A row as Settings lists it: one from the table, or one per lab.
#[derive(Clone, Copy)]
pub(super) enum Entry {
    Fixed(&'static Spec),
    /// One row per `[labs]` flag.
    Lab(&'static Lab),
}

impl Entry {
    /// Every row this window has: the fixed ones, then one per lab.
    fn every(desk: &Desk) -> impl Iterator<Item = Self> + '_ {
        let fixed = SPECS.iter().filter(move |spec| (spec.shown)(desk));
        (fixed.map(|spec| Self::Fixed(spec))).chain(LABS.iter().map(Self::Lab))
    }

    const fn category(self) -> Category {
        match self {
            Self::Fixed(spec) => spec.category,
            Self::Lab(_) => Category::Labs,
        }
    }

    fn matches(self, desk: &Desk, query: &str) -> bool {
        let (title, detail, value, aliases) = match self {
            Self::Fixed(spec) => (spec.title, (spec.detail)(), spec.value(desk), spec.aliases),
            Self::Lab(lab) => (
                lab.title,
                lab_detail(lab, desk),
                desk.lab_choice(lab)
                    .map_or_else(|| "Default".to_owned(), on_off),
                "labs feature flag experimental preview",
            ),
        };
        let category = self.category().name();
        let haystack = format!("{title} {detail} {category} {value} {aliases}").to_lowercase();
        query.split_whitespace().all(|word| haystack.contains(word))
    }

    pub(super) fn view(self, desk: &Desk, t: &Tokens) -> El {
        match self {
            Self::Fixed(spec) => spec.view(desk, t),
            Self::Lab(lab) => lab_toggle(lab, desk, t),
        }
    }
}

pub(super) fn category_value(category: Category, desk: &Desk) -> String {
    match category {
        Category::Appearance => theme_name(desk),
        Category::Terminal => font_size(desk),
        Category::Notifications => NOTIFICATIONS.value(desk),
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
