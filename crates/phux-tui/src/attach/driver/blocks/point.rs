//! What the pointer does: it picks a pane, drags a divider, selects, moves
//! through what a pane showed before, and is a program's that asked for it.

use phux_client::attach::input::make_named_key;
use phux_core::block::{Axis, BlockKey};
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::{ModSet, PhysicalKey};
use phux_protocol::input::mouse::{MouseAction, MouseButton, MouseEvent};

use super::acts::Does;
use super::face::{Face, Fault};
use super::keys;
use super::pane::Pane;
use crate::attach::driver::viewport::host_cell_px;
use crate::render::overlay::pointer_cell;

/// A divider that is held.
#[derive(Debug, Clone, Copy)]
pub(super) struct Drag {
    between: (BlockKey, BlockKey),
    axis: Axis,
    moved: bool,
}

impl Face {
    /// Whether an event is the bar's. What a pane or a divider holds is not,
    /// wherever it goes.
    pub(super) fn is_on_bar(&self, event: &MouseEvent) -> bool {
        let row = Some(pointer_cell(event.y));
        row == self.bar_row() && self.drag.is_none() && !self.pointer.is_held()
    }

    /// A press on a tab shows it, and one on the tab on screen goes back to
    /// the one before.
    pub(super) fn pointed_at_bar(&self, event: &MouseEvent) -> Does {
        if event.action == MouseAction::Press && event.button == MouseButton::Left {
            self.pressed_bar(pointer_cell(event.x))
        } else {
            Does::Nothing
        }
    }

    /// A divider that is pressed on goes along until it is let go, and only
    /// then others see it move. Whether the pointer is taken by that.
    async fn dragged(&mut self, event: &MouseEvent) -> Result<bool, Fault> {
        let (x, y) = (pointer_cell(event.x).into(), pointer_cell(event.y).into());
        let Some(mut drag) = self.drag else {
            let presses = event.action == MouseAction::Press && event.button == MouseButton::Left;
            let divider = self.tiles.divider_at(x, y, 0).filter(|_| presses);
            self.drag = divider.map(|divider| Drag {
                between: divider.between,
                axis: divider.axis,
                moved: false,
            });
            return Ok(self.drag.is_some());
        };
        match event.action {
            MouseAction::Motion => {
                let to = match drag.axis {
                    Axis::Row => x,
                    Axis::Column => y,
                };
                drag.moved |= self.put_divider(drag.between, to);
                self.drag = Some(drag);
                self.settle().await?;
            }
            MouseAction::Release => {
                self.drag = None;
                if drag.moved {
                    self.share_divider(drag.between).await?;
                }
            }
            MouseAction::Press => {}
        }
        Ok(true)
    }

    pub(super) async fn pointed(&mut self, event: MouseEvent) -> Result<(), Fault> {
        if self.dragged(&event).await? {
            return Ok(());
        }
        let cell = host_cell_px(&self.viewport);
        let extent = |block: BlockKey| Some(self.panes.get(&block)?.seen()?.extent());
        let to = self.pointer.event(event, &self.tiles, extent, cell);
        let Some((block, routed)) = to else {
            return Ok(());
        };
        if let Some(lines) = keys::wheel(&event) {
            return self.wheel(block, lines, routed).await;
        }
        let presses = event.action == MouseAction::Press && keys::is_button(&event);
        if presses && self.focus != Some(block) {
            if let Some(view) = self.link.mirror().view() {
                self.own.focus(view, block);
            }
            self.settle().await?;
        }
        if self.copy_with_pointer(block, &event) {
            return Ok(());
        }
        self.put(block, routed).await
    }

    /// The wheel is the program's if it asked for the pointer. One that has
    /// the screen to itself may want arrow keys. Else it moves through what
    /// the block showed before.
    async fn wheel(
        &mut self,
        block: BlockKey,
        lines: isize,
        routed: InputEvent,
    ) -> Result<(), Fault> {
        let Some(seen) = self.panes.get(&block).and_then(Pane::seen) else {
            return Ok(());
        };
        if !seen.is_back() {
            if seen.takes_pointer() {
                return self.put(block, routed).await;
            }
            if seen.wheel_is_arrows() {
                let up = lines < 0;
                let arrow = if up {
                    PhysicalKey::ArrowUp
                } else {
                    PhysicalKey::ArrowDown
                };
                for _ in 0..lines.unsigned_abs() {
                    let key = make_named_key(arrow, ModSet::empty());
                    self.put(block, InputEvent::Key(key)).await?;
                }
                return Ok(());
            }
        }
        self.scroll(block, lines).await
    }
}
