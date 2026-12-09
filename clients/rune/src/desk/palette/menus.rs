//! The native menu bar, built from the command table: each command with the
//! chord the window's effective keymap gives it, titled and checked by what
//! the window shows now, and rebuilt when either changes.

use rune::{App, MenuItem};

use super::super::Desk;
use crate::keys::{self, Keymap, Shortcut};

mod table;
#[cfg(test)]
mod tests;

use table::{FIND, MENUS, Row};

/// What the menu bar says about the window: the toggles' titles and checks,
/// and which commands have anything to act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is one independent fact the menu bar reads"
)]
pub(crate) struct MenuState {
    pub sidebar: bool,
    pub full_screen: bool,
    pub zoomed: bool,
    pub terminal: bool,
    pub tab: bool,
    pub locked: bool,
    pub session: bool,
    /// Developer mode is on: its commands are offered too.
    pub developer: bool,
}

impl Default for MenuState {
    /// A window opening: the sidebar shows, nothing is open yet.
    fn default() -> Self {
        Self {
            sidebar: true,
            full_screen: false,
            zoomed: false,
            terminal: false,
            tab: false,
            locked: false,
            session: false,
            developer: false,
        }
    }
}

/// One entry of the bar, before Rune makes it an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Entry {
    Item {
        action: Shortcut,
        title: &'static str,
        chord: Option<rune::Shortcut>,
        enabled: bool,
        checked: bool,
    },
    Line,
    Submenu {
        title: &'static str,
        items: Vec<Self>,
    },
}

/// Where an entry goes: its menu (`None` the app menu) and the native item
/// it follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Place {
    pub menu: Option<&'static str>,
    pub after: Option<&'static str>,
}

/// The menu bar as last handed to Rune, and the window facts it reads that
/// only the window's callbacks learn.
#[derive(Debug, Default)]
pub(crate) struct MenuBar {
    shown: Option<(Keymap, MenuState)>,
    /// The main window is full screen (`App::on_placement`).
    pub full_screen: bool,
}

/// The first chord `keys` gives `action`, as a key equivalent. A chord the
/// person took away gives none, so a menu never shows a key that does
/// something else.
fn chord(keys: &Keymap, action: Shortcut) -> Option<rune::Shortcut> {
    keys.chords(action).first()?.parse().ok()
}

/// The title a toggle reads in `state`; others keep the table's.
fn title(action: Shortcut, state: MenuState) -> Option<&'static str> {
    Some(match action {
        Shortcut::ToggleSidebar if state.sidebar => "Hide Sidebar",
        Shortcut::ToggleSidebar => "Show Sidebar",
        Shortcut::ToggleFullScreen if state.full_screen => "Exit Full Screen",
        Shortcut::ToggleFullScreen => "Enter Full Screen",
        _ => keys::command(action)?.title,
    })
}

/// Whether `action` has anything to act on in `state`.
const fn enabled(action: Shortcut, state: MenuState) -> bool {
    match action {
        Shortcut::CloseTab | Shortcut::LockTab | Shortcut::NextTab | Shortcut::PreviousTab => {
            state.tab
        }
        Shortcut::CloseSession => state.session,
        Shortcut::CloseTerminal
        | Shortcut::ZoomPane
        | Shortcut::SplitRight
        | Shortcut::SplitDown
        | Shortcut::SplitOnHost
        | Shortcut::Find
        | Shortcut::FindNext
        | Shortcut::FindPrevious
        | Shortcut::FindSelection
        | Shortcut::CopyMode
        | Shortcut::InsertPath
        | Shortcut::PromptUp
        | Shortcut::PromptDown
        | Shortcut::ScrollToBottom
        | Shortcut::QuickLook => state.terminal,
        _ => true,
    }
}

const fn checked(action: Shortcut, state: MenuState) -> bool {
    match action {
        Shortcut::ZoomPane => state.zoomed,
        Shortcut::LockTab => state.locked,
        _ => false,
    }
}

fn item(keys: &Keymap, action: Shortcut, state: MenuState) -> Option<Entry> {
    if keys::developer_only(action) && !state.developer {
        return None;
    }
    Some(Entry::Item {
        action,
        title: title(action, state)?,
        chord: chord(keys, action),
        enabled: enabled(action, state),
        checked: checked(action, state),
    })
}

/// Every entry of the bar, in order, with where it goes.
pub(crate) fn spec(keys: &Keymap, state: MenuState) -> Vec<(Place, Entry)> {
    let mut entries = Vec::new();
    for menu in MENUS {
        let place = Place {
            menu: menu.name,
            after: menu.after,
        };
        for row in menu.rows {
            let entry = match *row {
                Row::Do(action) => item(keys, action, state),
                Row::Line => Some(Entry::Line),
                Row::Find => Some(Entry::Submenu {
                    title: "Find",
                    items: FIND.iter().filter_map(|a| item(keys, *a, state)).collect(),
                }),
            };
            entries.extend(entry.map(|entry| (place, entry)));
        }
    }
    entries
}

/// The Rune item for `entry`, unplaced. Keys go to the window first, so a
/// chord behaves the same with the menu bar there; the window's own map
/// decides, and the item runs only when nothing there takes the key.
fn native(entry: Entry) -> MenuItem<Desk> {
    match entry {
        Entry::Item {
            action,
            title,
            chord,
            enabled,
            checked,
        } => {
            let item = MenuItem::with_action(title, move |desk: &mut Desk, tx| {
                desk.menu_command(action, tx);
            })
            .id(format!("{action:?}"))
            .keys_first()
            .enabled(enabled)
            .checked(checked);
            match chord {
                Some(chord) => item.key_equivalent(chord),
                None => item,
            }
        }
        Entry::Line => MenuItem::separator(),
        Entry::Submenu { title, items } => {
            MenuItem::submenu(title, items.into_iter().map(native)).id(format!("{title}Menu"))
        }
    }
}

/// The bar's items for Rune.
fn items(keys: &Keymap, state: MenuState) -> Vec<MenuItem<Desk>> {
    spec(keys, state)
        .into_iter()
        .map(|(place, entry)| {
            let item = native(entry);
            let item = match place.menu {
                Some(menu) => item.menu(menu),
                None => item,
            };
            match place.after {
                Some(anchor) => item.after(anchor),
                None => item,
            }
        })
        .collect()
}

/// The menu bar at launch, from the file's keys. Other platforms have no
/// native menu bar here; the palette reaches everything.
pub(crate) fn with_menus(app: App<Desk>, keys: &Keymap) -> App<Desk> {
    if !cfg!(target_os = "macos") {
        return app;
    }
    items(keys, MenuState::default())
        .into_iter()
        .fold(app, App::menu_item)
}

impl Desk {
    /// A menu pick: the same rule as the chord.
    pub(crate) fn menu_command(&mut self, action: Shortcut, tx: &mut rune::Tx) {
        match self.modal() {
            Some(modal) => self.modal_command(modal, action, tx),
            None => self.shortcut(action, tx),
        }
    }

    /// What the menu bar reads from this window now.
    fn menu_state(&self) -> MenuState {
        let tab = self.connection.tabs.list.iter().find(|tab| tab.active);
        MenuState {
            sidebar: self.sidebar_shown(),
            full_screen: self.features.menu_bar.full_screen,
            zoomed: self.connection.zoomed.is_some(),
            terminal: self.shown_resource().is_some(),
            tab: tab.is_some(),
            locked: tab.is_some_and(|tab| tab.locked),
            session: self.selected_key().is_some(),
            developer: self.developer_mode,
        }
    }

    /// Hand Rune the menu bar again when the keys or what it says changed.
    /// Only the main window speaks for the app: not the quick terminal, a
    /// window New Window opened, nor a phone.
    pub(in crate::desk) fn sync_menu(&mut self) {
        if !cfg!(target_os = "macos") && !rune::is_headless() {
            return;
        }
        let other = self.quick.is_some() || self.machines.extra.is_some();
        if other || self.phone.is_some() || self.native.is_some() {
            return;
        }
        let Some(window) = self.machines.window.clone() else {
            return;
        };
        let state = self.menu_state();
        let keys = &self.features.keys;
        if (self.features.menu_bar.shown.as_ref()).is_some_and(|(k, s)| k == keys && *s == state) {
            return;
        }
        let now = (keys.clone(), state);
        match window.set_menu(items(&now.0, now.1)) {
            // Not running yet: the next poll tries again.
            Err(rune::MenuError::NotRunning) => return,
            Err(error) => {
                crate::diag::note(crate::diag::EVENTS, &format!("menu bar unchanged: {error}"));
            }
            Ok(()) => {}
        }
        self.features.menu_bar.shown = Some(now);
    }

    /// The main window moved, resized or changed full screen.
    pub fn window_placed(&mut self, placement: rune::WindowPlacement) -> bool {
        if self.machines.extra.is_none() {
            super::super::window_frame::placed(&placement);
        }
        let full_screen = placement.full_screen;
        std::mem::replace(&mut self.features.menu_bar.full_screen, full_screen) != full_screen
    }
}
