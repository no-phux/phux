//! Rows that pick one of a few values: colour scheme, density, font, font
//! features, Liquid Glass, animation, ground, notifications corner, Undo
//! Close and last tab, and Option as Meta. A press opens the platform's
//! pop-up menu with the current value checked over the row, as a native
//! settings pane's pop-up button does; where there is none (Linux, the
//! phone) the kit's menu opens at the row instead. Before this each press
//! stepped to the next value.

use phux_config_core::rune::{MotionStyle, OptionAsMeta};
use phux_config_core::views::Density;
use rune::{El, HasPopup, PopupMenu, Tx};
use rune_kit::{Menu, MenuItem};

use super::{Category, Desk, Spec, Tokens, always, desktop_only, never};
use crate::desk::PhoneStyle;
use crate::grid;
use crate::ui::kit_overlay;
use crate::ui::tokens::Paint;

/// A row's choices as `(id, title)`, in the order the menu lists them.
type Options = Vec<(String, String)>;

/// One choice row.
#[derive(Clone, Copy)]
pub(in crate::ui::settings) struct Choice {
    pub key: &'static str,
    /// The value the row shows.
    pub value: fn(&Desk) -> String,
    pub options: fn(&Desk) -> Options,
    /// The id of the option that is current.
    pub current: fn(&Desk) -> String,
    pub pick: fn(&mut Desk, &str),
}

impl Choice {
    pub(super) fn view(self, spec: &Spec, desk: &Desk, t: &Tokens) -> El {
        let value = (self.value)(desk);
        let row = spec
            .link_row(self.key, &value, desk, t)
            .disclosure_mark(up_down)
            .on_press_tx(move |d, tx| self.open(d, tx))
            .build(t)
            .a11y_value(value)
            .has_popup(HasPopup::Menu);
        if desk.settings_ui.choice_menu == Some(self.key) {
            self.kit_menu(row, desk, t)
        } else {
            row
        }
    }

    /// The native pop-up over the row, or the kit's menu where the platform
    /// has none.
    fn open(self, desk: &mut Desk, tx: &mut Tx) {
        if !rune::popup_menu_supported() {
            desk.settings_ui.choice_menu = Some(self.key);
            return;
        }
        let menu = PopupMenu::picker((self.options)(desk), &(self.current)(desk));
        tx.popup_menu(menu, self.key, move |d: &mut Desk, picked, _| {
            if let Some(id) = picked {
                (self.pick)(d, id);
            }
        });
    }

    /// The kit's menu anchored at `row`, the current value checked.
    fn kit_menu(self, row: El, desk: &Desk, t: &Tokens) -> El {
        let current = (self.current)(desk);
        let mut menu = Menu::new(format!("{}-menu", self.key))
            .trigger(row)
            .open(true)
            .on_close(|d: &mut Desk| d.settings_ui.choice_menu = None);
        for (id, title) in (self.options)(desk) {
            let checked = id == current;
            let item = MenuItem::new(title)
                .checked(checked)
                .on_select(move |d: &mut Desk| {
                    d.settings_ui.choice_menu = None;
                    (self.pick)(d, &id);
                });
            menu = menu.item(item);
        }
        let mut layer = Vec::new();
        let anchor = menu.build(&t.kit, &mut layer);
        for overlay in layer {
            kit_overlay(overlay);
        }
        anchor
    }
}

/// The pop-up button's mark: a chevron up over one down.
fn up_down(t: &Tokens) -> El {
    rune::icon(&crate::ui::icons::CHEVRON_UP_DOWN, t.icon.size.md)
        .key("choice-mark")
        .color(t.roles.text.faint.paint())
        .a11y_hidden()
}

fn titled(options: &[(&str, &str)]) -> Options {
    (options.iter())
        .map(|(id, title)| ((*id).to_owned(), (*title).to_owned()))
        .collect()
}

pub(super) const PHONE_STYLE: Spec = Spec {
    category: Category::Appearance,
    title: "Style",
    detail: |_| "Classic uses raised controls. Angular uses flat surfaces and square corners.",
    aliases: "interface shape relief depth classic angular",
    shown: |d| d.phone.is_some(),
    managed: never,
    row: super::Row::Choice(Choice {
        key: "settings-style",
        value: |d| d.settings.phone_style.title().to_owned(),
        options: |_| titled(&PhoneStyle::ALL.map(|s| (s.id(), s.title()))),
        current: |d| d.settings.phone_style.id().to_owned(),
        pick: Desk::choose_phone_style,
    }),
};

const AUTO: &str = "auto";
const LIGHT: &str = "light";
const DARK: &str = "dark";

/// Which scheme the window's theme is in: Auto while it follows the system.
fn scheme(desk: &Desk) -> &'static str {
    match desk.settings.theme.map(|t| t.dark) {
        None => AUTO,
        Some(false) => LIGHT,
        Some(true) => DARK,
    }
}

const SCHEMES: [(&str, &str); 3] = [(AUTO, "Auto"), (LIGHT, "Light"), (DARK, "Dark")];

/// Auto, Light or Dark, as onboarding's Look step offers them.
pub(super) const SCHEME: Spec = Spec {
    category: Category::Appearance,
    title: "Colour scheme",
    detail: |_| "Auto follows the system's light or dark appearance.",
    aliases: "light dark auto appearance mode color colour scheme night",
    shown: always,
    managed: never,
    row: super::Row::Choice(Choice {
        key: "settings-scheme",
        value: |d| {
            let id = scheme(d);
            (SCHEMES.iter().find(|(i, _)| *i == id))
                .map_or("Auto", |(_, t)| t)
                .to_owned()
        },
        options: |_| titled(&SCHEMES),
        current: |d| scheme(d).to_owned(),
        pick: |d, id| match id {
            LIGHT => d.choose_scheme(Some(false)),
            DARK => d.choose_scheme(Some(true)),
            _ => d.choose_scheme(None),
        },
    }),
};

const COMFORTABLE: &str = "comfortable";
const COMPACT: &str = "compact";

pub(super) const DENSITY: Spec = Spec {
    category: Category::Appearance,
    title: "Density",
    detail: |_| {
        "Comfortable rows show where each pane is; compact rows and pane headers are \
         tighter."
    },
    aliases: "compact comfortable spacing rows tight dense",
    shown: desktop_only,
    managed: never,
    row: super::Row::Choice(Choice {
        key: "settings-density",
        value: Desk::density_label,
        options: |_| titled(&[(COMFORTABLE, "Comfortable"), (COMPACT, "Compact")]),
        current: |d| match d.density() {
            Density::Comfortable => COMFORTABLE.to_owned(),
            Density::Compact => COMPACT.to_owned(),
        },
        pick: |d, id| match id {
            COMPACT => d.set_density(Density::Compact),
            _ => d.set_density(Density::Comfortable),
        },
    }),
};

/// The id the system's monospace goes by in the menu: its family is empty.
const SYSTEM_FONT: &str = "system";

/// What the Font row calls a family.
fn font_title(family: &str) -> String {
    match family {
        "" => "System".to_owned(),
        "JetBrainsMonoNL Nerd Font Mono" => "JetBrains Mono (built in)".to_owned(),
        family => family.to_owned(),
    }
}

fn font_id(family: &str) -> String {
    if family.is_empty() {
        SYSTEM_FONT.to_owned()
    } else {
        family.to_owned()
    }
}

/// The listed families, and the one prefs name when it isn't listed.
fn font_options(desk: &Desk) -> Options {
    let current = desk.settings.font_family.as_str();
    let listed = grid::FONT_CHOICES.contains(&current);
    let own = (!listed).then_some(current);
    (grid::FONT_CHOICES.iter().copied().chain(own))
        .map(|family| (font_id(family), font_title(family)))
        .collect()
}

pub(super) const FONT: Spec = Spec {
    category: Category::Terminal,
    title: "Font",
    detail: |_| "Terminal font. One that isn't installed shows the system's.",
    aliases: "typeface family monospace",
    shown: always,
    managed: never,
    row: super::Row::Choice(Choice {
        key: "settings-font",
        value: |d| font_title(&d.settings.font_family),
        options: font_options,
        current: |d| font_id(&d.settings.font_family),
        pick: |d, id| d.set_font(if id == SYSTEM_FONT { "" } else { id }),
    }),
};

/// The preset the font features in use are, for the picker's check; a
/// list `[rune] font-features` sets is none of them.
fn feature_name(desk: &Desk) -> Option<&'static str> {
    (grid::FONT_FEATURES.iter())
        .find(|(_, f)| *f == desk.settings.font_features)
        .map(|(name, _)| *name)
}

pub(super) const FONT_FEATURES: Spec = Spec {
    category: Category::Terminal,
    title: "Font features",
    detail: |_| "OpenType features the terminal's font draws with, where it has them.",
    aliases: "opentype stylistic set slashed zero ss01 typography",
    shown: always,
    managed: |d| d.file.font_features.is_some(),
    row: super::Row::Choice(Choice {
        key: "settings-font-features",
        value: |d| feature_name(d).unwrap_or("Custom").to_owned(),
        options: |_| {
            (grid::FONT_FEATURES.iter())
                .map(|(name, _)| ((*name).to_owned(), (*name).to_owned()))
                .collect()
        },
        current: |d| feature_name(d).unwrap_or_default().to_owned(),
        pick: |d, id| {
            let features = grid::FONT_FEATURES.iter().find(|(name, _)| *name == id);
            d.set_font_features(features.map_or("", |(_, f)| f));
        },
    }),
};

/// The glass the row offers, in percent; 0 is solid.
const GLASS_STEPS: [u8; 4] = [0, 40, 70, 100];

fn glass_title(percent: u8) -> String {
    if percent == 0 {
        "Solid".to_owned()
    } else {
        format!("{percent}%")
    }
}

pub(super) const GLASS_CHOICE: Choice = Choice {
    key: "settings-glass",
    value: |d| glass_title(d.settings.glass),
    options: |_| {
        (GLASS_STEPS.iter())
            .map(|p| (p.to_string(), glass_title(*p)))
            .collect()
    },
    current: |d| d.settings.glass.to_string(),
    pick: |d, id| {
        if let Ok(percent) = id.parse() {
            d.set_glass(percent);
        }
    },
};

/// Animation's styles, in the order the menu lists them; each id is the
/// title the row shows.
const MOTIONS: [MotionStyle; 3] = [MotionStyle::Natural, MotionStyle::Snappy, MotionStyle::Off];

pub(super) const MOTION_CHOICE: Choice = Choice {
    key: "settings-motion",
    value: Desk::motion_label,
    options: |_| {
        MOTIONS
            .into_iter()
            .map(Desk::motion_title)
            .map(|name| (name.to_owned(), name.to_owned()))
            .collect()
    },
    current: Desk::motion_label,
    pick: |d, id| {
        if let Some(style) = MOTIONS.into_iter().find(|s| Desk::motion_title(*s) == id) {
            d.set_motion(style);
        }
    },
};

pub(super) const OPTION_META_CHOICE: Choice = Choice {
    key: "set-option-meta",
    value: |d| Desk::option_as_meta_title(d.settings.option_as_meta).to_owned(),
    options: |_| {
        (OptionAsMeta::ALL.into_iter())
            .map(Desk::option_as_meta_title)
            .map(|name| (name.to_owned(), name.to_owned()))
            .collect()
    },
    current: |d| Desk::option_as_meta_title(d.settings.option_as_meta).to_owned(),
    pick: |d, id| {
        if let Some(keys) =
            (OptionAsMeta::ALL.into_iter()).find(|k| Desk::option_as_meta_title(*k) == id)
        {
            d.set_option_as_meta(keys);
        }
    },
};

#[cfg(test)]
#[path = "choice_tests.rs"]
mod tests;
