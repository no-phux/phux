//! The block on the screen: its picture, and where the person is in it.

use std::collections::BTreeMap;
use std::sync::Arc;

use phux_client_core::blocks::Card;
use phux_client_core::shown::{Fit, Heard, Letter, Of, Picture, Shown};
use phux_client_runtime::engine::TerminalTheme;
use phux_client_runtime::publication::GridFrame;
use phux_client_runtime::shown::Frames;
use phux_core::block::BlockKey;
use phux_protocol::ids::ResourceId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::ViewUp;
use phux_protocol::v2::server::{Failure, ToClient};

use super::Say;
use super::find::Find;
use super::paper::{self, Paper};

/// The smallest a picture is drawn that has another's size. Smaller, its
/// letters are hard to read on a phone: the rest is a drag away.
const SMALLEST: f32 = 0.85;

/// One block, and how it is looked at.
pub(crate) struct Pane {
    pub(crate) block: BlockKey,
    pub(crate) shown: Shown,
    frames: Frames,
    /// What is painted.
    pub(crate) frame: Option<Arc<GridFrame>>,
    /// Whether there is something newer to paint.
    stale: bool,
    /// The run that is shown, which is the one that gets what is typed.
    pub(crate) run: Option<wire::RunId>,
    /// Whether this phone's size was asked for, for everybody.
    pub(crate) claimed: bool,
    /// How wide this phone has room for.
    room: u32,
    /// It comes in no format that this app draws, and never did.
    no_picture: bool,
    /// How far the first line on screen is above the room, less than one
    /// line of it.
    rise: f32,
    /// Where the person moved a picture larger than the room to, from its
    /// top left. `None`: where the cursor is.
    at: Option<[f32; 2]>,
    /// What is looked for in it, while the bar for that is open.
    pub(crate) find: Option<Find>,
    /// The text that it shows, if it is one.
    pub(crate) paper: Option<Paper>,
    /// Since when each button in it is where it is now, by its key.
    pub(super) lain: BTreeMap<String, f64>,
    /// Who reads it.
    pub(super) you: Option<String>,
}

/// Where a picture lies in its room.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Lie {
    /// How much smaller it is drawn.
    pub(crate) scale: f32,
    /// How far it is up and left of the room's corner, in points.
    pub(crate) at: [f32; 2],
    /// How much of it does not fit.
    over: [f32; 2],
}

/// What a move through a picture did.
#[derive(Debug, Default)]
pub(crate) struct Moved {
    /// Asks the server for older lines.
    pub(crate) up: Option<ViewUp>,
    /// How far the finger went past the oldest line.
    pub(crate) past: f32,
}

impl std::fmt::Debug for Pane {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pane")
            .field("block", &self.block)
            .field("run", &self.run)
            .finish_non_exhaustive()
    }
}

impl Lie {
    /// Whether some of it is beside the room.
    pub(crate) fn is_wide(&self) -> bool {
        self.over[0] > 0.0
    }

    /// Whether a finger that goes by `dx` brings more of it in.
    pub(crate) fn has_more(&self, dx: f32) -> bool {
        // Not for a rounding error.
        const SOME: f32 = 0.5;
        if dx < 0.0 {
            self.over[0] - self.at[0] > SOME
        } else {
            self.at[0] > SOME
        }
    }

    /// A point of the room, in the points of the whole picture.
    pub(crate) fn inside(&self, at: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| ((at[i] + self.at[i]) / self.scale).max(0.0))
    }
}

impl Pane {
    /// `None`: the engine can't be made, and there is nothing to draw with.
    pub(crate) fn new(block: BlockKey, number: u32) -> Option<Self> {
        let nothing = wire::Size {
            width: 1,
            height: 1,
            unit: wire::Open::Known(wire::SizeUnit::Cells),
            cell: None,
        };
        Some(Self {
            block,
            shown: Shown::new(nothing).with_texts(paper::FORMATS),
            frames: Frames::new(ResourceId::local(number)).ok()?,
            frame: None,
            stale: false,
            run: None,
            claimed: false,
            room: 0,
            no_picture: false,
            rise: 0.0,
            at: None,
            find: None,
            paper: None,
            lain: BTreeMap::new(),
            you: None,
        })
    }

    /// Take a message of the server, if it is about this view.
    pub(super) fn hear(&mut self, message: &ToClient) -> bool {
        let is_undrawable = matches!(message, ToClient::Failed(failed)
            if failed.outcome == Some(Failure::NoFormat));
        match self.shown.hear(message) {
            Ok(Heard::Other) => return false,
            Ok(Heard::Opened) => {
                if let ToClient::ViewOpened(opened) = message {
                    self.run = Some(opened.run);
                }
            }
            Ok(Heard::Quiet) => {}
            // Without an engine there is no picture, and the card says so.
            Ok(Heard::Draw) | Err(_) => self.stale = true,
        }
        if matches!(message, ToClient::CutReady(_)) {
            self.paper = self
                .shown
                .text()
                .map(|text| Paper::read(text, self.you.as_deref()));
            if self.paper.is_some() {
                self.frame = None;
            }
            self.no_picture = false;
        }
        self.no_picture |= is_undrawable && self.frame.is_none();
        true
    }

    /// What to say so that the view is open at `size`.
    pub(super) fn fit(
        &mut self,
        size: &wire::Size,
        of: Of,
        number: impl FnOnce() -> u32,
        block: wire::BlockRef,
    ) -> Option<Say> {
        self.room = size.width;
        match self.shown.fit(size, of) {
            Fit::Fits => None,
            Fit::Resize(resize) => Some(resize.into()),
            Fit::Open => {
                let mut open = self.shown.open(number(), block);
                // Someone who looks from a phone does not squeeze the desk.
                open.gives_way = Some(true);
                Some(open.into())
            }
        }
    }

    /// Whether it is as wide as this phone, as far as is known.
    pub(super) fn has_our_size(&self) -> bool {
        let frame = self.frame.as_ref();
        frame.is_none_or(|frame| u32::from(frame.cols) == self.room)
    }

    /// Draw what is new since the last frame, before one is painted.
    pub(crate) fn draw(&mut self) {
        if !std::mem::take(&mut self.stale) {
            return;
        }
        // Not at each message: a button that is back before a frame was drawn
        // never left its place, and nobody says again since when it is there.
        self.forget_buttons();
        if let Some(picture) = self.shown.seen() {
            self.frame = self.frames.draw(picture).ok();
        }
    }

    /// Choose the words between two letters, or nothing.
    pub(crate) fn choose(&mut self, words: Option<(Letter, Letter)>) {
        let Some(picture) = self.shown.seen() else {
            return;
        };
        match words {
            Some((from, to)) => {
                let _ = picture.choose(from, to);
            }
            None => picture.choose_nothing(),
        }
        self.redraw();
    }

    /// Draw it although nothing came: what is marked in it is other.
    pub(super) fn redraw(&mut self) {
        self.stale = true;
        self.draw();
    }

    /// Give it the colors of a theme. Whether that was possible.
    pub(crate) fn dress(&mut self, theme: Option<&TerminalTheme>) -> bool {
        self.stale = true;
        self.shown.dress(theme.map(Into::into).as_ref()).is_ok()
    }

    /// Whether its program tells a paste from typing.
    pub(crate) fn brackets_pastes(&self) -> bool {
        self.seen().is_some_and(Picture::brackets_pastes)
    }

    pub(crate) fn seen(&self) -> Option<&Picture> {
        self.shown.seen()
    }

    /// Why there is no picture, in the words of the server where it has any.
    pub(crate) fn why(&self) -> Option<&str> {
        if self.no_picture {
            return Some("This phone can't draw it yet.");
        }
        self.shown.why()
    }

    /// Whether what is typed has somewhere to go, or may soon.
    pub(crate) fn takes_typing(&self) -> bool {
        !self.is_only_read() && (self.frame.is_some() || self.shown.why().is_none())
    }

    /// Whether it is a text that nothing is typed into.
    pub(crate) const fn is_only_read(&self) -> bool {
        self.paper.is_some() && !self.shown.takes_input()
    }

    /// Whether it can be told something: it runs, or did when it was last
    /// heard of.
    pub(super) fn is_told(&self) -> bool {
        self.is_only_read() && self.shown.why().is_none()
    }

    /// Whether the card says more than the picture: there is none, or it is
    /// not the block's any more.
    pub(crate) fn wants_card(&self, card: &Card) -> bool {
        self.shown.why().is_some() || (self.is_blank() && card.note.is_some())
    }

    const fn is_blank(&self) -> bool {
        self.frame.is_none() && self.paper.is_none()
    }

    /// Where the picture lies in a `room`, at cells of `cell` points.
    pub(crate) fn lie(&self, cell: [f32; 2], room: [f32; 2]) -> Option<Lie> {
        let frame = self.frame.as_ref()?;
        let full = [
            f32::from(frame.cols) * cell[0],
            f32::from(frame.rows) * cell[1],
        ];
        // As wide as the room, so that lines are whole where that can be read.
        let scale = (room[0] / full[0]).clamp(SMALLEST, 1.0);
        let over = [0, 1].map(|i| (full[i] * scale - room[i]).max(0.0));
        let cursor = [
            f32::from(frame.cursor.col) * cell[0],
            f32::from(frame.cursor.row) * cell[1],
        ];
        let follow = [0, 1].map(|i| ((cursor[i] + cell[i]) * scale - room[i]).clamp(0.0, over[i]));
        let at = self.at.unwrap_or(follow);
        let at = [0, 1].map(|i| at[i].clamp(0.0, over[i]));
        Some(Lie { scale, at, over })
    }

    /// How far the first line is above the room.
    pub(crate) const fn rise(&self) -> f32 {
        self.rise
    }

    /// Move the picture sideways by `dx` points, right when positive.
    pub(crate) fn slide(&mut self, dx: f32, cell: [f32; 2], room: [f32; 2]) {
        if let Some(lie) = self.lie(cell, room).filter(|lie| lie.over[0] > 0.0) {
            let x = (lie.at[0] - dx).clamp(0.0, lie.over[0]);
            self.at = Some([x, lie.at[1]]);
        }
    }

    /// Move the picture down by `dy` points: first what does not fit in the
    /// room, then the lines from before.
    pub(crate) fn scroll(&mut self, dy: f32, cell: [f32; 2], room: [f32; 2]) -> Moved {
        let Some(lie) = self.lie(cell, room) else {
            return Moved::default();
        };
        let below = self.seen().map_or(0, Picture::below);
        let height = cell[1] * lie.scale;
        let was = if below > 0 {
            lie.over[1] + lines(below, height) - self.rise
        } else {
            lie.over[1] - lie.at[1]
        };
        let to = (was + dy).max(0.0);
        if to <= lie.over[1] {
            self.rise = 0.0;
            // At the end again: from now on where the cursor is.
            let stays = to > 0.0 || lie.over[0] > 0.0;
            self.at = stays.then_some([lie.at[0], lie.over[1] - to]);
            if below > 0 {
                self.shown.come_back();
                self.stale = true;
            }
            return Moved::default();
        }
        self.at = Some([lie.at[0], 0.0]);
        self.go_back(to - lie.over[1], height, below)
    }

    /// Have the end of the picture `up` points below the room.
    fn go_back(&mut self, up: f32, line: f32, below: u64) -> Moved {
        // Not one line more for a rounding error.
        let target = whole((up / line - 0.001).ceil());
        let by =
            i64::try_from(below).unwrap_or(i64::MAX) - i64::try_from(target).unwrap_or(i64::MAX);
        let asks = (by != 0)
            .then(|| self.shown.scroll(isize::try_from(by).unwrap_or(0)))
            .flatten();
        let now = self.seen().map_or(0, Picture::below);
        self.stale = true;
        let past = up - lines(now, line);
        self.rise = (-past).clamp(0.0, line);
        Moved {
            up: asks,
            past: past.max(0.0),
        }
    }

    /// Have a letter in the room, with lines around it. A place that is on
    /// screen already stays where it is.
    pub(crate) fn go_to(&mut self, (column, row): Letter, cell: [f32; 2], room: [f32; 2]) {
        let Some((lie, first, rows)) = self
            .lie(cell, room)
            .zip(self.seen())
            .map(|(lie, seen)| (lie, seen.first(), i64::from(seen.extent().1)))
        else {
            return;
        };
        let wanted = i64::from(row);
        if !(first..first + rows).contains(&wanted) {
            let by = wanted - rows / 2 - first;
            self.shown.scroll(isize::try_from(by).unwrap_or(0));
            self.rise = 0.0;
            self.stale = true;
        }
        let row = wanted - self.seen().map_or(first, Picture::first);
        let row = f32::from(u16::try_from(row).unwrap_or(0));
        let place = [f32::from(column), row];
        // Only a picture larger than the room has places beside it.
        let at = [0, 1].map(|i| {
            let size = cell[i] * lie.scale;
            let from = place[i] * size;
            let is_seen = from >= lie.at[i] && from + size <= lie.at[i] + room[i];
            let middle = (from - room[i] / 2.0).clamp(0.0, lie.over[i]);
            if is_seen { lie.at[i] } else { middle }
        });
        self.at = lie.over.iter().any(|over| *over > 0.0).then_some(at);
    }

    /// Back to what it shows now, where the cursor is. Whether it was
    /// elsewhere.
    pub(crate) fn come_back(&mut self) -> bool {
        let was = self.shown.come_back() || self.at.is_some();
        self.rise = 0.0;
        self.at = None;
        if was {
            self.stale = true;
        }
        was
    }
}

/// A count of lines, from points.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a cast stops at the ends"
)]
const fn whole(lines: f32) -> u64 {
    lines as u64
}

/// How tall so many lines are.
#[expect(
    clippy::cast_precision_loss,
    reason = "points on a screen; history is far shorter than where that shows"
)]
fn lines(count: u64, line: f32) -> f32 {
    count as f32 * line
}

#[cfg(test)]
mod tests {
    use phux_protocol::v2::server::Failed;
    use phux_protocol::wire::frame::ErrorCode;

    use super::super::block_ref;
    use super::*;

    /// What the card says of a block whose view was refused.
    fn why(code: ErrorCode, outcome: Failure, message: &str) -> Option<String> {
        let block = BlockKey::from_bytes([7; 16]);
        let host = wire::HostKey::from_bytes([1; 16]);
        let mut pane = Pane::new(block, 1)?;
        let size = wire::Size {
            width: 40,
            height: 20,
            unit: wire::Open::Known(wire::SizeUnit::Cells),
            cell: None,
        };
        pane.fit(&size, Of::default(), || 1, block_ref(host, block))?;
        let is_ours = pane.hear(&ToClient::Failed(Failed {
            request_id: Some(1),
            code,
            message: message.to_owned(),
            refusal: None,
            outcome: Some(outcome),
            operation: None,
        }));
        assert!(is_ours);
        pane.why().map(str::to_owned)
    }

    #[test]
    fn only_a_format_it_does_not_know_is_what_a_phone_cannot_draw() {
        let kept = "it has ended, and nothing it showed was kept";
        let ended = why(ErrorCode::NotFound, Failure::Refused, kept);
        assert_eq!(ended.as_deref(), Some(kept));

        let other = why(ErrorCode::Unsupported, Failure::NoFormat, "it comes as x");
        assert_eq!(other.as_deref(), Some("This phone can't draw it yet."));
    }
}
