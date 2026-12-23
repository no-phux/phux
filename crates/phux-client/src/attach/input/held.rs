//! The mouse button that is held down.
use phux_protocol::input::InputEvent;
use phux_protocol::input::mouse::{MouseAction, MouseButton};

/// Gives a release the button that was pressed. X10 and urxvt-1015 reports
/// leave it out, and a drag ends only with the release of its own button.
#[derive(Debug, Default)]
pub(super) struct HeldButton(Option<MouseButton>);

impl HeldButton {
    pub(super) const fn new() -> Self {
        Self(None)
    }

    pub(super) fn name_release(&mut self, events: &mut [InputEvent]) {
        for event in events {
            let InputEvent::Mouse(mouse) = event else {
                continue;
            };
            match (mouse.action, mouse.button) {
                (
                    MouseAction::Press,
                    MouseButton::Left | MouseButton::Middle | MouseButton::Right,
                ) => self.0 = Some(mouse.button),
                (MouseAction::Release, MouseButton::Unknown) => {
                    mouse.button = self.0.take().unwrap_or(MouseButton::Unknown);
                }
                (MouseAction::Release, _) | (MouseAction::Motion, MouseButton::Unknown) => {
                    self.0 = None;
                }
                _ => {}
            }
        }
    }
}
