//! What the actions of the terminal UI are called and do: one [`ActionSpec`]
//! each, with its description, parameters and [`Palette`] placement.
//!
//! `docs/reference/actions.md`, the key reference and what `phux config
//! migrate` tells an agent all come from [`ACTIONS`].

use std::collections::BTreeMap;

use phux_config::keybind::ResolvedAction;

/// The section a palette action groups under, in palette order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Category {
    /// Pane-level actions: split, kill, focus, resize, zoom, cycle.
    Pane,
    /// Tab actions: new/kill/cycle/rename/pick.
    Window,
    /// Session actions: new/rename/pick.
    Session,
    /// phux's own chrome: sidebar, help, detach.
    View,
}

impl Category {
    /// The section-header label shown above this category's rows (also
    /// the palette-placement column of the generated actions reference).
    pub(crate) const fn header(self) -> &'static str {
        match self {
            Self::Pane => "Pane",
            Self::Window => "Tab",
            Self::Session => "Session",
            Self::View => "phux",
        }
    }
}

/// One action, declared once.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ActionSpec {
    /// Canonical action name (an
    /// [`ACTION_NAMES`](phux_config::vocab::ACTION_NAMES) entry).
    pub(crate) name: &'static str,
    /// One-line human description for the generated actions reference.
    pub(crate) description: &'static str,
    /// The parameter surface for the generated reference page (`""` for a
    /// bare action); documentation only.
    pub(crate) params: &'static str,
    /// Where the command palette offers it, if anywhere.
    pub(crate) palette: Palette,
}

/// An action's place in the command palette.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Palette {
    /// A row under `category`.
    Row {
        /// Short title the palette lists, in the sentence case of a menu
        /// item (`Split right`); a trailing ellipsis marks one that asks
        /// for more.
        title: &'static str,
        /// The section the row groups under.
        category: Category,
        /// Inline args the row commits, so it commits a runnable action
        /// rather than a half-specified one that would bell.
        args: &'static [(&'static str, ArgValue)],
    },
    /// Deliberately no row, for `reason` (rendered in the generated
    /// reference so the omission reads as deliberate).
    Hidden {
        /// Why the palette has no row for it.
        reason: &'static str,
    },
}

/// A `const`-constructible argument value (`toml::Value` is not).
#[derive(Debug, Clone, Copy)]
pub(crate) enum ArgValue {
    /// A string-valued arg, e.g. `direction = "vertical"`.
    Str(&'static str),
    /// An integer-valued arg, e.g. `amount = 5`.
    Int(i64),
}

impl ArgValue {
    fn to_toml(self) -> toml::Value {
        match self {
            Self::Str(s) => toml::Value::String(s.to_owned()),
            Self::Int(n) => toml::Value::Integer(n),
        }
    }
}

impl ActionSpec {
    /// The [`ResolvedAction`] this action's palette row commits, the same
    /// shape a keybinding produces (no args for a hidden action).
    pub(crate) fn resolved_action(&self) -> ResolvedAction {
        let args = match self.palette {
            Palette::Row { args, .. } => args,
            Palette::Hidden { .. } => &[],
        };
        ResolvedAction {
            action: self.name.to_owned(),
            args: args
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.to_toml()))
                .collect::<BTreeMap<_, _>>(),
        }
    }

    /// The palette title and section, when the palette offers this action.
    pub(crate) const fn palette_row(&self) -> Option<(&'static str, Category)> {
        match self.palette {
            Palette::Row {
                title, category, ..
            } => Some((title, category)),
            Palette::Hidden { .. } => None,
        }
    }
}

/// The registry row named `name`, if any. An older name (`new-window`)
/// finds its canonical row (`new-tab`).
pub(crate) fn find(name: &str) -> Option<&'static ActionSpec> {
    let name = phux_config::vocab::canonical_action(name);
    ACTIONS.iter().find(|spec| spec.name == name)
}

/// A palette row: name, [`Category`], title, and the args it
/// commits, then the reference page's description and optional params.
macro_rules! row {
    ($name:literal, $category:ident, $title:literal, $args:tt, $description:literal) => {
        row!($name, $category, $title, $args, $description, "")
    };
    ($name:literal, $category:ident, $title:literal, [$($arg:expr),*],
     $description:literal, $params:literal) => {
        ActionSpec {
            name: $name,
            description: $description,
            params: $params,
            palette: Palette::Row {
                title: $title,
                category: Category::$category,
                args: &[$($arg),*],
            },
        }
    };
}

/// A row the palette omits: name and why, then the reference
/// page's description and optional params.
macro_rules! hidden {
    ($name:literal, $reason:expr, $description:literal) => {
        hidden!($name, $reason, $description, "")
    };
    ($name:literal, $reason:expr, $description:literal, $params:literal) => {
        ActionSpec {
            name: $name,
            description: $description,
            params: $params,
            palette: Palette::Hidden { reason: $reason },
        }
    };
}

mod hidden_rows;
pub(crate) mod legend;
mod palette_rows;

use hidden_rows::HIDDEN_ROWS;
use palette_rows::PALETTE_ROWS;

/// Every action: the palette's rows in palette order, then the
/// actions it deliberately omits. A test pins the names to `ACTION_NAMES`.
pub(crate) const ACTIONS: &[ActionSpec] = &concat_rows();

/// [`PALETTE_ROWS`] then [`HIDDEN_ROWS`], joined at compile time.
const fn concat_rows() -> [ActionSpec; PALETTE_ROWS.len() + HIDDEN_ROWS.len()] {
    let mut rows = [PALETTE_ROWS[0]; PALETTE_ROWS.len() + HIDDEN_ROWS.len()];
    let mut i = 0;
    while i < PALETTE_ROWS.len() {
        rows[i] = PALETTE_ROWS[i];
        i += 1;
    }
    let mut j = 0;
    while j < HIDDEN_ROWS.len() {
        rows[PALETTE_ROWS.len() + j] = HIDDEN_ROWS[j];
        j += 1;
    }
    rows
}

#[cfg(test)]
mod tests;
