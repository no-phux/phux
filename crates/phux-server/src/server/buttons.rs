//! The buttons of a mouse that viewers hold.
//!
//! Whoever leaves can't let go of one any more. The server does it for them,
//! outside of what they saw: in it that would be a click, and nobody clicked.

use phux_core::block::BlockKey;
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::ModSet;
use phux_protocol::input::mouse::{MouseAction, MouseButton, MouseEvent};
use phux_protocol::v2::client::Act;
use phux_protocol::v2::terminal::{EVENT, event_bytes, read_event};
use phux_resource::creator::{Input, Tag};

use super::host::Server;
use super::same;
use super::sizes::ViewId;

/// A terminal's wheel is four buttons, and nobody holds those.
const fn is_held_down(button: MouseButton) -> bool {
    matches!(
        button,
        MouseButton::Left
            | MouseButton::Right
            | MouseButton::Middle
            | MouseButton::Eight
            | MouseButton::Nine
    )
}

impl Server {
    /// Remember what this input holds, or lets go of.
    pub(super) fn holds_button(&mut self, id: ViewId, input: &Input) {
        if input.format.as_str() != EVENT {
            return;
        }
        let Some(InputEvent::Mouse(mouse)) = read_event(&input.body.0) else {
            return;
        };
        if mouse.action == MouseAction::Motion || !is_held_down(mouse.button) {
            return;
        }
        let held = self.views.held.entry(id).or_default();
        held.retain(|button| *button != mouse.button);
        if mouse.action == MouseAction::Press {
            held.push(mouse.button);
        }
        if held.is_empty() {
            self.views.held.remove(&id);
        }
    }

    /// This view is over: let go of what it held and no other one does.
    pub(super) fn lets_go(&mut self, id: ViewId, block: BlockKey) {
        let Some(mut held) = self.views.held.remove(&id) else {
            return;
        };
        let views = &self.views;
        let others = views.held.iter().filter(|(other, _)| {
            let view = views.all.get(other);
            view.is_some_and(|view| view.block == block)
        });
        let others: Vec<_> = others.flat_map(|(_, held)| held).collect();
        held.retain(|button| !others.contains(&button));
        let Ok(format) = Tag::new(EVENT) else {
            return;
        };
        for button in held {
            let event = InputEvent::Mouse(MouseEvent {
                action: MouseAction::Release,
                button,
                mods: ModSet::empty(),
                x: -1.0,
                y: -1.0,
            });
            let input = Input {
                format: format.clone(),
                body: event_bytes(&event).into(),
                act: same::act(Act::Pointer),
                operation: None,
                quiet_ms: None,
                for_reader: None,
            };
            // One that is over holds nothing.
            drop(self.registry.input(block, input));
        }
    }
}
