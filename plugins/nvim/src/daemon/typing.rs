//! Input from a pane: which window it means, and getting it to Neovim.

use super::{
    Daemon, Surface,
    delivery::{Action, Batch},
};
use crate::input::{Event as Input, Mouse};
use rmpv::Value;

impl Daemon {
    /// The physical pane is authoritative at admission. Never recapture its
    /// target later, even if a window closes or WinEnter arrives out of order.
    pub(super) fn on_input(&mut self, id: u32, bytes: &[u8]) {
        let Some(s) = self.pane_mut(id).and_then(|p| p.surface.as_mut()) else {
            return;
        };
        let events = s.parser.feed(bytes);
        if events.is_empty() {
            return;
        }
        self.delivery.push(Batch {
            pane: id,
            win: self.pane(id).and_then(|p| p.win),
            events: compact(events),
        });
        self.pump_delivery();
    }

    pub(super) fn pump_delivery(&mut self) {
        if self.delivery_req.is_some() {
            return;
        }
        while let Some(action) = self.delivery.next() {
            if let Action::Refused(id, why) = action {
                eprintln!("phux-nvim: refused input from pane {id}: {why}");
                continue;
            }
            if !matches!(action, Action::Fence) && !self.delivery_target_live() {
                if let Some(Action::Refused(id, why)) = self.delivery.refuse("target closed") {
                    eprintln!("phux-nvim: refused input from pane {id}: {why}");
                }
                continue;
            }
            self.delivery_req = Some(self.delivery_request(action));
            self.nvim.flush();
            break;
        }
    }

    fn delivery_target_live(&self) -> bool {
        let Some((pane, win)) = self.delivery.target() else {
            return false;
        };
        self.pane(pane).is_some_and(|p| p.win == Some(win)) && self.grids.grid_of(win).is_some()
    }

    fn delivery_request(&mut self, action: Action) -> (u32, Option<usize>) {
        let id = match action {
            Action::Mode => self.nvim.request("nvim_get_mode", vec![]),
            Action::Select(win) => self
                .nvim
                .lua("return phux_nvim.select(...)", vec![win.into()]),
            Action::Fence => {
                return (
                    self.nvim.request("nvim_input", vec!["<Ignore>".into()]),
                    Some(8),
                );
            }
            Action::Send(id, event) => return self.send_input(id, event),
            Action::Refused(..) => unreachable!("handled by pump"),
        };
        (id, None)
    }

    pub(super) fn delivery_response(&mut self, id: u32, ok: bool, result: &Value) {
        let Some((request, expected)) = self.delivery_req else {
            return;
        };
        if id != request {
            return;
        }
        self.delivery_req = None;
        // A short write (or marker failure) cannot be retried against global
        // current. Stop this editor rather than risk misdirecting accepted keys.
        if expected.is_some_and(|n| result.as_u64() != Some(n as u64)) {
            eprintln!("phux-nvim: input queue failed; refusing remaining input");
            self.done = true;
            return;
        }
        let blocking = result
            .as_map()
            .and_then(|m| m.iter().find(|(k, _)| k.as_str() == Some("blocking")))
            .and_then(|(_, v)| v.as_bool())
            .unwrap_or(false);
        let accepted = ok && result.as_bool() != Some(false);
        if let Some(Action::Refused(pane, why)) = self.delivery.response(accepted, blocking) {
            eprintln!("phux-nvim: refused input from pane {pane}: {why}");
        }
        self.pump_delivery();
    }

    fn send_input(&mut self, id: u32, event: Input) -> (u32, Option<usize>) {
        match event {
            Input::Key(k) => {
                let n = k.len();
                (self.nvim.request("nvim_input", vec![k.into()]), Some(n))
            }
            Input::Paste(text, phase) => {
                let (_, win) = self.delivery.target().expect("validated target");
                (
                    self.nvim.lua(
                        "return phux_nvim.paste(...)",
                        vec![win.into(), text.into(), phase.into()],
                    ),
                    None,
                )
            }
            Input::Mouse(m) => {
                let grid = self
                    .pane(id)
                    .and_then(|p| p.win)
                    .and_then(|w| self.grids.grid_of(w))
                    .expect("validated target");
                (self.send_mouse(id, grid, m), None)
            }
        }
    }

    fn send_mouse(&mut self, id: u32, grid: u32, m: Mouse) -> u32 {
        let s = self
            .pane_mut(id)
            .and_then(|p| p.surface.as_mut())
            .expect("validated surface");
        let (grid, row, col) = route(s, grid, &m);
        self.nvim.request(
            "nvim_input_mouse",
            vec![
                m.button.into(),
                m.action.into(),
                m.mods.into(),
                grid.into(),
                row.into(),
                col.into(),
            ],
        )
    }
}

/// Bound each input call well below Neovim's low-level input buffer capacity.
fn compact(events: Vec<Input>) -> std::collections::VecDeque<Input> {
    let mut out = std::collections::VecDeque::new();
    for event in events {
        if let Input::Key(k) = &event
            && let Some(Input::Key(prev)) = out.back_mut()
            && prev.len() + k.len() <= 1024
        {
            prev.push_str(k);
            continue;
        }
        out.push_back(event);
    }
    out
}

/// The grid a mouse event lands on, and where on it: the topmost float
/// under it, or the float its button went down on.
fn route(s: &mut Surface, grid: u32, m: &Mouse) -> (u32, i32, i32) {
    let held = matches!(m.action, "drag" | "release");
    let hit = if held && s.grab.is_some() {
        s.grab
    } else {
        s.view
            .rects
            .iter()
            .rev()
            .find(|r| r.contains(m.row, m.col))
            .copied()
    };
    if m.is_press() && m.button != "wheel" {
        s.grab = hit;
    }
    if m.action == "release" {
        s.grab = None;
    }
    hit.map_or((grid, m.row, m.col), |t| {
        (t.grid, (m.row - t.row).max(0), (m.col - t.col).max(0))
    })
}
