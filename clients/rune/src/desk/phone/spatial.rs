//! A continuous, proportional map of one group. Unlike the core's cell
//! rasterizer this has no dividers, minimum-cell freezing, or integer rounding.
//! Camera, minimap and navigation all use these same rectangles.

use phux_client_core::layout::{Direction, LayoutNode, SplitDir};
use phux_protocol::ids::ResourceId;
use rune::{Key, KeyEvent};

use super::super::Desk;
use super::super::input::Modal;

const COMMIT: f32 = 28.0;
/// Rune stores f32 edges and snaps them in device subpixels. A finite but
/// enormous world can lose a pane's entire width when subtracting its edges.
const MAX_CANVAS: f32 = 16_384.0;

/// The first deliberate movement owns the gesture, but not its sign:
/// the finger may reverse along that axis without drifting into another pane.
#[derive(Debug, Clone, Copy)]
pub(super) enum Axis {
    Horizontal,
    Vertical,
}

impl Axis {
    pub(super) fn of([dx, dy]: [f32; 2]) -> Self {
        if dx.abs() > dy.abs() {
            Self::Horizontal
        } else {
            Self::Vertical
        }
    }

    fn direction(self, [dx, dy]: [f32; 2]) -> Direction {
        match self {
            Self::Horizontal if dx < 0.0 => Direction::Right,
            Self::Horizontal => Direction::Left,
            Self::Vertical if dy < 0.0 => Direction::Down,
            Self::Vertical => Direction::Up,
        }
    }

    const fn project(self, [dx, dy]: [f32; 2]) -> [f32; 2] {
        match self {
            Self::Horizontal => [dx, 0.0],
            Self::Vertical => [0.0, dy],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    /// Zero-area leaves remain in the picker, but must not divide the camera
    /// by zero or win an ambiguous hit on a split boundary.
    pub(crate) fn has_area(self) -> bool {
        self.w > 0.0 && self.h > 0.0
    }
}

pub(crate) fn rects(tree: &LayoutNode) -> Vec<(ResourceId, Rect)> {
    let mut out = Vec::new();
    walk(
        tree,
        Rect {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        },
        &mut out,
    );
    out
}

fn walk(tree: &LayoutNode, bounds: Rect, out: &mut Vec<(ResourceId, Rect)>) {
    match tree {
        LayoutNode::Leaf(id) => out.push((id.clone(), bounds)),
        LayoutNode::Split {
            dir,
            ratio,
            left,
            right,
        } => {
            let ratio = if ratio.is_finite() {
                ratio.clamp(0.0, 1.0)
            } else {
                0.5
            };
            let (a, b) = divide(bounds, *dir, ratio);
            walk(left, a, out);
            walk(right, b, out);
        }
    }
}

fn divide(r: Rect, dir: SplitDir, ratio: f32) -> (Rect, Rect) {
    match dir {
        SplitDir::Horizontal => {
            let w = r.w * ratio;
            (
                Rect { w, ..r },
                Rect {
                    x: r.x + w,
                    w: r.w - w,
                    ..r
                },
            )
        }
        SplitDir::Vertical => {
            let h = r.h * ratio;
            (
                Rect { h, ..r },
                Rect {
                    y: r.y + h,
                    h: r.h - h,
                    ..r
                },
            )
        }
    }
}

/// Both camera and pane placement must take the same fallback. Otherwise a
/// stage-sized fallback camera would still draw the tiny literal focus rect.
pub(crate) fn camera_fallback(focus: Rect, [w, h]: [f32; 2]) -> bool {
    if !focus.has_area() {
        return true;
    }
    ![w / focus.w, h / focus.h]
        .iter()
        .all(|span| span.is_finite() && *span <= MAX_CANVAS)
}

/// Canvas `[width, height, left, top]` at the destination. Collapsed or
/// precision-unsafe focus gets a stage-sized, focused-only presentation.
/// The literal map and retained group remain unchanged.
pub(crate) fn camera(focus: Rect, [w, h]: [f32; 2]) -> [f32; 4] {
    if camera_fallback(focus, [w, h]) {
        return [w, h, 0.0, 0.0];
    }
    let (cw, ch) = (w / focus.w, h / focus.h);
    [cw, ch, -focus.x * cw, -focus.y * ch]
}

/// Coordinates along the requested direction and across it, plus extents.
fn axes(r: Rect, dir: Direction) -> [f32; 4] {
    let (x, y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    match dir {
        Direction::Left => [-x, y, r.w, r.h],
        Direction::Right => [x, y, r.w, r.h],
        Direction::Up => [-y, x, r.h, r.w],
        Direction::Down => [y, x, r.h, r.w],
    }
}

fn neighbor_score(from: Rect, to: Rect, dir: Direction) -> Option<[f32; 3]> {
    let [a, b, w, h] = axes(from, dir);
    let [c, d, v, z] = axes(to, dir);
    if c <= a {
        return None;
    }
    let across = (d - b).abs();
    Some([
        (across - f32::midpoint(h, z)).max(0.0),
        (c - a - f32::midpoint(w, v)).max(0.0),
        across,
    ])
}

pub(crate) fn toward(tree: &LayoutNode, focus: &ResourceId, dir: Direction) -> Option<ResourceId> {
    let all = rects(tree);
    let from = all.iter().find(|(id, _)| id == focus)?.1;
    all.iter()
        .filter(|(id, _)| id != focus)
        .filter_map(|(id, r)| Some((id, neighbor_score(from, *r, dir)?)))
        .min_by(|(_, a), (_, b)| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(id, _)| id.clone())
}

impl Desk {
    /// Find and confirmation live inside the pane. They block navigation,
    /// but must not inert their own field along with the terminal canvas.
    pub fn phone_content_blocked(&self) -> bool {
        self.modal()
            .is_some_and(super::super::input::Modal::takes_pointer)
    }

    pub fn phone_picker_visible(&self) -> bool {
        self.modal() == Some(Modal::PhonePicker)
    }

    pub const fn phone_stage_laid_out(&mut self, size: [f32; 2]) {
        if let Some(phone) = self.phone.as_mut() {
            phone.stage = size;
        }
    }

    pub const fn phone_shell_laid_out(&mut self, rect: [f32; 4]) {
        if let Some(phone) = self.phone.as_mut() {
            phone.shell = rect;
        }
    }

    pub fn phone_picker(&mut self) {
        if self.modal().is_some() {
            return;
        }
        if let Some(phone) = self.phone.as_mut() {
            phone.picker = !phone.picker;
        }
    }

    pub const fn close_phone_picker(&mut self) {
        if let Some(phone) = self.phone.as_mut() {
            phone.picker = false;
        }
    }

    /// The Rune modal owns physical keys and paste; drawn keys are routed
    /// here synchronously as well, so no key can outlive this picker.
    pub fn phone_picker_key(&mut self, event: &KeyEvent) -> bool {
        match event.key {
            Key::Escape | Key::Enter => self.close_phone_picker(),
            Key::Left => self.phone_toward(Direction::Left),
            Key::Right => self.phone_toward(Direction::Right),
            Key::Up => self.phone_toward(Direction::Up),
            Key::Down => self.phone_toward(Direction::Down),
            Key::Tab => return false,
            _ => {}
        }
        true
    }

    /// Accessible explicit actions use the very same neighbors as swipes.
    pub fn phone_toward(&mut self, dir: Direction) {
        if matches!(self.modal(), None | Some(Modal::PhonePicker)) {
            self.focus_toward(dir);
        }
    }

    pub fn phone_pick(&mut self, id: &ResourceId) {
        if !matches!(self.modal(), None | Some(Modal::PhonePicker)) {
            return;
        }
        self.focus_pane(id);
        if let Some(phone) = self.phone.as_mut() {
            phone.picker = false;
        }
    }

    pub fn phone_has_splits(&self) -> bool {
        matches!(self.navigation_tree(), Some(LayoutNode::Split { .. }))
    }

    /// The panes of the tab on screen, in its order, while it is split; the
    /// one shown is the phone's one pane at a time.
    pub fn phone_split_panes(&self) -> Vec<ResourceId> {
        match self.navigation_tree() {
            Some(tree @ LayoutNode::Split { .. }) => phux_client_core::layout::leaves(tree),
            _ => Vec::new(),
        }
    }

    /// Which of [`Self::phone_split_panes`] is shown, counted from one, and
    /// how many there are.
    pub fn phone_pane_place(&self) -> Option<(usize, usize)> {
        let panes = self.phone_split_panes();
        let at = panes
            .iter()
            .position(|id| Some(id) == self.shown_resource())?;
        Some((at + 1, panes.len()))
    }

    fn swipe_neighbor(&self, axis: Axis, travel: [f32; 2]) -> Option<ResourceId> {
        toward(
            self.navigation_tree()?,
            self.shown_resource()?,
            axis.direction(travel),
        )
    }

    pub(crate) fn pane_swipe_blocked(&self) -> bool {
        self.modal().is_some() || self.connection.find.is_some()
    }

    pub(super) fn begin_pane_swipe(&mut self, axis: Axis, travel: [f32; 2]) -> bool {
        if self.pane_swipe_blocked() || self.swipe_neighbor(axis, travel).is_none() {
            return false;
        }
        if let Some(phone) = self.phone.as_mut() {
            phone.navigation = Some(axis);
        }
        true
    }

    /// The finger's travel toward a neighbour, carrying the canvas. True
    /// when the view must run: the swipe ended (a modal or find covered
    /// it). Otherwise only the canvas's live travel moved.
    pub(super) fn move_pane_swipe(&mut self, travel: [f32; 2]) -> bool {
        if self.pane_swipe_blocked() {
            self.end_pane_swipe(travel, true, [0.0; 2]);
            return true;
        }
        let Some(axis) = self.phone.as_ref().and_then(|phone| phone.navigation) else {
            return false;
        };
        let resistance = self.pane_resistance(axis, travel);
        if let Some(phone) = self.phone.as_mut() {
            let [dx, dy] = axis.project(travel);
            let [w, h] = phone.stage;
            phone.travel = [
                dx.clamp(-w * 0.65, w * 0.65) * resistance,
                dy.clamp(-h * 0.65, h * 0.65) * resistance,
            ];
            phone.follow.travel_at(phone.travel);
        }
        false
    }

    /// How much of the finger's travel the canvas takes: all of it toward
    /// a neighbour, a fifth where there is none.
    fn pane_resistance(&self, axis: Axis, travel: [f32; 2]) -> f32 {
        if self.swipe_neighbor(axis, travel).is_some() {
            1.0
        } else {
            0.2
        }
    }

    /// The finger lifted at `speed` (points a second, across and down):
    /// the canvas springs from there to its place, the next pane's when
    /// the swipe went far enough.
    pub(super) fn end_pane_swipe(&mut self, travel: [f32; 2], cancelled: bool, speed: [f32; 2]) {
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        let axis = phone.navigation.take();
        phone.travel = [0.0; 2];
        let Some(axis) = axis.filter(|_| !cancelled && !self.pane_swipe_blocked()) else {
            if let Some(phone) = self.phone.as_mut() {
                phone.follow.travel_home([0.0; 2]);
            }
            return;
        };
        let resistance = self.pane_resistance(axis, travel);
        let [vx, vy] = axis.project(speed);
        let [dx, dy] = axis.project(travel);
        let next = (dx.hypot(dy) >= COMMIT)
            .then(|| self.swipe_neighbor(axis, travel))
            .flatten();
        // Committed, the canvas is already where the finger left it beside
        // the next pane's camera: it carries on from there at its speed.
        // The focus change comes first, so nothing it resets can start the
        // canvas again from rest after the speed is handed on.
        if let Some(next) = next {
            self.focus_pane(&next);
        }
        if let Some(phone) = self.phone.as_mut() {
            phone.follow.travel_home([vx * resistance, vy * resistance]);
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::touch::grid_actions;
