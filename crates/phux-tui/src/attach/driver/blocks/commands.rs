//! Finding out what can be done: the command palette, and the popup with the
//! keys that may follow the prefix.
//!
//! Both are 1.x's. Here they are told what there is, and that is only what
//! this terminal UI can do. An action is in them once [`super::acts::does`]
//! knows it.

use phux_client_core::blocks::{Own, SessionView};
use phux_config::KeybindingsCfg;
use phux_config::keybind::ResolvedAction;
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::{KeyAction, PhysicalKey};
use tokio::time::Instant;

use super::acts::{Does, does};
use super::bar;
use super::change::About;
use super::face::Face;
use crate::attach::action_registry::palette_items;
use crate::attach::driver::config_ui::{push_which_key_overlay, update_which_key_deadline};
use crate::attach::input_dispatch::run_action::{PALETTE_LIVE_KEY, finder, led_by_recent};
use crate::attach::input_dispatch::tab_row;
use crate::render::overlay::SelectItem;
use crate::settings::WhichKey;

/// The person's keys that do something here, and when to show them.
#[derive(Debug)]
pub(super) struct Help {
    bound: KeybindingsCfg,
    popup: WhichKey,
    /// When the popup comes, while only the prefix was pressed.
    due: Option<Instant>,
}

impl Help {
    pub(super) fn new(mut bound: KeybindingsCfg, popup: WhichKey) -> Self {
        bound
            .prefix_table
            .retain(|_, action| can(&(&*action).into()));
        Self {
            bound,
            popup,
            due: None,
        }
    }
}

/// Whether it does something here. The modes are the keymap's own.
fn can(action: &ResolvedAction) -> bool {
    matches!(action.action.as_str(), "enter-mode" | "exit-mode")
        || !matches!(does(action), Does::NotYet(_))
}

/// Every command there is here, and every tab.
fn rows(bound: &KeybindingsCfg, own: &Own, view: Option<&SessionView>) -> Vec<SelectItem> {
    let mut commands = palette_items(Some(bound), &[], &[]);
    commands.retain(|row| row.is_header() || can(&row.action));
    let mut rows = led_by_recent(commands);
    if let Some(view) = view {
        rows.push(SelectItem::header(view.session().name.clone()));
        rows.extend(view.tabs().enumerate().map(|(at, tab)| {
            let (_, name) = bar::label(own, view, tab);
            tab_row(at, &name, tab.blocks().count())
        }));
    }
    rows
}

impl Face {
    fn commands(&self) -> Vec<SelectItem> {
        rows(
            &self.person.help.bound,
            &self.own,
            self.link.mirror().view(),
        )
    }

    /// Let the person choose what to do.
    pub(super) fn show_commands(&mut self) {
        let palette = finder(self.commands(), &self.person.theme)
            .with_placeholder("Search commands and tabs");
        self.dialog.about = Some(About::Commands);
        self.dialog.overlays.push(Box::new(palette));
        self.redraw_all();
    }

    /// The tabs may be others now, or in another order.
    pub(super) fn follow_commands(&mut self) {
        if self.dialog.is_open() && matches!(self.dialog.about, Some(About::Commands)) {
            let rows = self.commands();
            self.dialog.overlays.refresh_items(PALETTE_LIVE_KEY, &rows);
            self.redraw_all();
        }
    }

    /// When the popup is due, if it is.
    pub(super) fn popup_due(&mut self) -> Option<Instant> {
        let help = &mut self.person.help;
        update_which_key_deadline(
            &mut help.due,
            self.person.keys.is_pending(),
            help.popup.enabled,
            self.dialog.overlays.is_active(),
            Instant::now(),
            help.popup.delay,
        );
        help.due
    }

    pub(super) fn pop_up(&mut self) {
        self.person.help.due = None;
        let shows = push_which_key_overlay(
            &mut self.dialog.overlays,
            &self.person.keys.resolver,
            &self.person.help.bound,
            &self.person.theme,
        );
        if shows {
            self.redraw_all();
        }
    }

    /// What a person does ends the popup, and still does what it does. Only
    /// escape is for the popup, and ends the prefix too. Whether this was.
    pub(super) fn ends_popup(&mut self, event: &InputEvent) -> bool {
        if !self.dialog.overlays.top_is_passthrough() {
            return false;
        }
        let escapes = match event {
            InputEvent::Key(key) if key.action == KeyAction::Press => {
                key.key == PhysicalKey::Escape
            }
            InputEvent::Mouse(_) => false,
            _ => return false,
        };
        let is_key = matches!(event, InputEvent::Key(_));
        if escapes || !is_key {
            self.person.keys.resolver.reset();
        }
        self.dialog.overlays.dismiss();
        self.redraw_all();
        escapes
    }
}

#[cfg(test)]
mod tests {
    use phux_config::KeybindingsCfg;

    use super::{Does, Help, Own, can, does, rows};
    use crate::settings::WhichKey;

    type Failed = Box<dyn std::error::Error>;

    fn bound() -> Result<KeybindingsCfg, Failed> {
        let config = phux_config::parse_with_defaults("", "config.toml".as_ref())?;
        let popup = WhichKey {
            enabled: true,
            delay: std::time::Duration::ZERO,
        };
        Ok(Help::new(config.keybindings, popup).bound)
    }

    #[test]
    fn it_offers_what_it_can_do_and_nothing_else() -> Result<(), Failed> {
        let rows = rows(&bound()?, &Own::new(None), None);
        let has = |label: &str| rows.iter().any(|row| row.label == label);
        assert!(has("Split below") && has("Kill tab…") && has("Detach"));
        assert!(!has("Settings") && !has("Toggle sidebar"));
        for pair in rows.windows(2) {
            assert!(!pair[0].is_header() || !pair[1].is_header());
        }
        let commands = rows.iter().filter(|row| !row.is_header());
        for row in commands {
            assert!(!matches!(does(&row.action), Does::NotYet(_)));
        }
        let split = rows.iter().find(|row| row.label == "Split below");
        assert!(split.is_some_and(|row| row.secondary.is_some()));
        Ok(())
    }

    #[test]
    fn the_popup_has_only_keys_that_do_something() -> Result<(), Failed> {
        let bound = bound()?;
        let keys = &bound.prefix_table;
        // Settings are not here yet, and the resize mode is.
        assert!(!keys.contains_key("S") && keys.contains_key("R"));
        assert!(keys.contains_key("?") && keys.contains_key("d"));
        assert!(keys.values().all(|action| can(&action.into())));
        Ok(())
    }
}
