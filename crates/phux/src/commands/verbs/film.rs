//! A whole session in one picture, for a snapshot and for a recording: the
//! blocks of a tab, the lines between them, and why one does not run. It only
//! looks. No block gets another size for it, and none counts as seen.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::time::Duration;

use phux_client::blocks::{Link, LinkError};
use phux_client_core::blocks::{Area, Measure, Own, SessionView, Tiles};
use phux_client_core::shown::{Fit, Heard, Of, Shown};
use phux_core::SessionKey;
use phux_core::block::{Axis, BlockKey, Outcome, RunState};
use phux_core::screen::{CellStyle, RenderedFrame};
use phux_protocol::v2::client::ViewClose;
use phux_protocol::v2::server::ToClient;
use phux_protocol::v2::{Size, SizeUnit};
use phux_record::{Canvas, Cells, Sampler};
use tokio::time::{Instant, sleep_until, timeout_at};

use super::{EXIT_FAILURE, Refusal, codes};

/// How long the first pictures may take. A creator has 10 s for one.
const DRAWS_WITHIN: Duration = Duration::from_secs(15);
/// The least time between two frames.
const FRAME: Duration = Duration::from_millis(16);
/// Most lines a note takes.
const NOTE_LINES: usize = 3;

/// See the [module](self).
pub(super) struct Film {
    link: Link,
    own: Own,
    canvas: Canvas,
    size: Cells,
    tiles: Tiles,
    focus: Option<BlockKey>,
    panes: BTreeMap<BlockKey, Pane>,
    drawn: Instant,
    /// When the next frame may be drawn, if one is due.
    due: Option<Instant>,
}

struct Pane {
    shown: Shown,
    sampler: Sampler,
    /// What it showed last.
    seen: Option<RenderedFrame>,
    /// Why there is no more to see, on top of what it shows.
    note: Option<String>,
}

impl Film {
    /// Look at a session, at the tab with `at` if that is there.
    pub(super) async fn open(
        mut link: Link,
        session: SessionKey,
        at: Option<BlockKey>,
        size: Cells,
    ) -> Result<Self, Refusal> {
        link.watch(session).await?;
        let size = (size.0.max(1), size.1.max(1));
        let mut own = Own::new(Some(link.client()));
        if let (Some(view), Some(block)) = (link.mirror().view(), at) {
            own.focus(view, block);
        }
        let mut film = Self {
            link,
            own,
            canvas: Canvas::new(size),
            size,
            tiles: Tiles {
                spots: Vec::new(),
                dividers: Vec::new(),
            },
            focus: None,
            panes: BTreeMap::new(),
            drawn: Instant::now(),
            due: None,
        };
        let draws = async {
            let mut is_here = film.settle().await?;
            while is_here && !film.is_drawn() {
                is_here = film.hear().await?;
            }
            Ok(())
        };
        match timeout_at(Instant::now() + DRAWS_WITHIN, draws).await {
            Err(_) => Err(undrawn("the blocks were not drawn in time")),
            Ok(Err(why)) => Err(why),
            Ok(Ok(())) => {
                film.due = Some(film.drawn);
                Ok(film)
            }
        }
    }

    /// The bytes of the next frame, which goes on from the one before. The
    /// first has the picture of every block in it. `None`: nothing is left to
    /// look at, or the server went away. Let a call come to its end: one that is
    /// dropped may take what it heard with it.
    pub(super) async fn next(&mut self) -> Result<Option<Vec<u8>>, Refusal> {
        while self.focus.is_some() {
            let due = self.due;
            let is_here = tokio::select! {
                heard = self.link.next() => self.take(heard).await?,
                () = sleep_until(due.unwrap_or(self.drawn)), if due.is_some() => {
                    let bytes = self.draw()?;
                    if !bytes.is_empty() {
                        return Ok(Some(bytes));
                    }
                    true
                }
            };
            if !is_here {
                break;
            }
        }
        Ok(None)
    }

    /// The last frame, in cells.
    pub(super) const fn frame(&self) -> &RenderedFrame {
        self.canvas.frame()
    }

    /// Whether there is all to show of every block that comes by itself, if
    /// only why there is no more.
    fn is_drawn(&self) -> bool {
        let is_drawn =
            |pane: &Pane| pane.shown.is_here() || (pane.shown.is_over() && pane.note.is_some());
        self.focus.is_some() && self.panes.values().all(is_drawn)
    }

    async fn hear(&mut self) -> Result<bool, Refusal> {
        let heard = self.link.next().await;
        self.take(heard).await
    }

    /// Take a message. `false`: there is nothing more to look at.
    async fn take(&mut self, heard: Result<ToClient, LinkError>) -> Result<bool, Refusal> {
        let message = match heard {
            Ok(message) => message,
            Err(why) if why.is_lost() || matches!(why, LinkError::Dismissed) => return Ok(false),
            Err(why) => return Err(why.into()),
        };
        let mut panes = self.panes.values_mut();
        let heard = panes.find_map(|pane| match pane.shown.hear(&message) {
            Ok(Heard::Other) => None,
            heard => Some(heard),
        });
        match (heard.transpose().map_err(undrawn)?, message) {
            (Some(Heard::Quiet), _) => return Ok(true),
            (None, ToClient::ViewOpened(view)) => {
                // It was closed before it was open.
                let stream = view.stream;
                self.link.send(ViewClose { stream }).await?;
            }
            _ => {}
        }
        self.due.get_or_insert(self.drawn + FRAME);
        self.settle().await
    }

    /// Fit everything to the session as it is now: which blocks are drawn and
    /// where, and a view of each. `false`: there is nothing to draw.
    async fn settle(&mut self) -> Result<bool, Refusal> {
        if self.link.mirror().is_gone() {
            return Ok(false);
        }
        let Some(view) = self.link.mirror().view() else {
            return Ok(true); // It is being read again.
        };
        self.own.settle(view);
        let Some(screen) = self.own.screen(view) else {
            return Ok(false);
        };
        let area = Area {
            x: 0,
            y: 0,
            width: self.size.0.into(),
            height: self.size.1.into(),
        };
        self.focus = Some(screen.focus);
        self.tiles = screen.tile(area, Measure::CELLS);
        let of_tile = |tile: &phux_client_core::blocks::Tile| {
            let key = tile.spot.drawn;
            (key, tile.area, Of::now(view, key), note(view, key))
        };
        let wanted: Vec<_> = self.tiles.spots.iter().map(of_tile).collect();
        let is_gone = |key: &BlockKey| !wanted.iter().any(|(other, ..)| other == key);
        let gone: Vec<_> = self.panes.extract_if(.., |key, _| is_gone(key)).collect();
        for (_, mut pane) in gone {
            if let Some(close) = pane.shown.leave() {
                self.link.send(close).await?;
            }
        }
        for (key, area, of, state) in wanted {
            self.fit(key, area, of).await?;
            if let Some(pane) = self.panes.get_mut(&key) {
                let over = pane.shown.why().filter(|_| !pane.shown.is_here());
                pane.note = state.or_else(|| over.map(str::to_owned));
            }
        }
        Ok(true)
    }

    /// See that a block has a view.
    async fn fit(&mut self, key: BlockKey, area: Area, of: Of) -> Result<(), Refusal> {
        // Only what it would be here. The server is told no size.
        let size = Size {
            width: area.width,
            height: area.height,
            unit: SizeUnit::Cells.into(),
            cell: None,
        };
        let pane = match self.panes.entry(key) {
            Entry::Occupied(had) => had.into_mut(),
            Entry::Vacant(new) => new.insert(Pane {
                shown: Shown::new(size.clone()),
                sampler: Sampler::new().map_err(undrawn)?,
                seen: None,
                note: None,
            }),
        };
        if pane.shown.fit(&size, of) == Fit::Open {
            let request = self.link.number();
            let mut open = pane.shown.open(request, self.link.block(key)?);
            open.size = None;
            open.only_looks = Some(true);
            self.link.send(open).await?;
        }
        Ok(())
    }

    fn draw(&mut self) -> Result<Vec<u8>, Refusal> {
        self.due = None;
        self.drawn = Instant::now();
        self.canvas.clear();
        for divider in &self.tiles.dividers {
            let ((x, y), (width, height)) = place(divider.area);
            let mark = match divider.axis {
                Axis::Row => "│",
                Axis::Column => "─",
            };
            for row in y..y.saturating_add(height) {
                let line = mark.repeat(width.into());
                self.canvas.text(&line, (x, row), CellStyle::default());
            }
        }
        for tile in &self.tiles.spots {
            let Some(pane) = self.panes.get_mut(&tile.spot.drawn) else {
                continue;
            };
            let (at, size) = place(tile.area);
            let cursor = pane.draw(&mut self.canvas, at, size)?;
            if self.focus == Some(tile.spot.drawn) {
                self.canvas.cursor(cursor);
            }
        }
        Ok(self.canvas.update())
    }
}

impl Pane {
    /// Draw it, and say where its cursor is, if that is to be seen.
    fn draw(
        &mut self,
        canvas: &mut Canvas,
        at: Cells,
        size: Cells,
    ) -> Result<Option<Cells>, Refusal> {
        if let Some(picture) = self.shown.seen() {
            let sampled = self.sampler.sample(picture.terminal(), picture.number());
            if let Some(sampled) = sampled.map_err(undrawn)? {
                self.seen = Some(sampled.frame);
            }
        }
        if let Some(seen) = &self.seen {
            canvas.pane(seen, at, size);
        }
        if let Some(note) = &self.note {
            put(canvas, note, at, size);
            return Ok(None);
        }
        let cursor = self.seen.as_ref().and_then(|seen| seen.cursor.as_ref());
        let cursor = cursor.filter(|it| it.visible && it.x < size.0 && it.y < size.1);
        Ok(cursor.map(|it| (at.0 + it.x, at.1 + it.y)))
    }
}

/// Why a session is not drawn.
fn undrawn(why: impl std::fmt::Display) -> Refusal {
    Refusal::new(codes::CLI_ERROR, why.to_string(), "", EXIT_FAILURE)
}

fn place(area: Area) -> (Cells, Cells) {
    let cell = |n: u32| u16::try_from(n).unwrap_or(u16::MAX);
    (
        (cell(area.x), cell(area.y)),
        (cell(area.width), cell(area.height)),
    )
}

/// A few words on the last lines of an area.
fn put(canvas: &mut Canvas, text: &str, (x, y): Cells, (width, height): Cells) {
    let lines = wrap(text, width.into());
    let shown = u16::try_from(lines.len()).unwrap_or(height).min(height);
    let style = CellStyle {
        inverse: true,
        ..CellStyle::default()
    };
    for (row, line) in (y.saturating_add(height - shown)..).zip(&lines[..shown.into()]) {
        canvas.text(&format!("{line:<0$}", width.into()), (x, row), style);
    }
}

/// Words on lines of so many cells. Some come from a server, and anything but
/// plain letters could take two cells.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let plain: String = text.chars().filter(|c| (' '..='~').contains(c)).collect();
    let mut lines: Vec<String> = Vec::new();
    for word in plain.split_whitespace() {
        let word = &word[..word.len().min(width)];
        match lines.last_mut() {
            Some(line) if line.len() + 1 + word.len() <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines.truncate(NOTE_LINES);
    lines
}

/// What to say on a block that does not run, and what enter does there.
fn note(view: &SessionView, key: BlockKey) -> Option<String> {
    let block = view.block(key)?;
    let said = || view.live_of(key)?.status.as_ref()?.note.as_deref();
    // What its creator says of starting it.
    let with_note =
        |what: &str| said().map_or_else(|| what.to_owned(), |it| format!("{what} {it}"));
    let Some(run) = block.run.as_deref() else {
        let what = with_note("This was not started yet.");
        return Some(what + " Press Enter to start it.");
    };
    match run.state {
        RunState::Starting | RunState::Running | RunState::Stopping => return None,
        RunState::Lost => {
            let what = "The server lost hold of this. It may still be running.";
            return Some(format!("{what} Press Enter to end it."));
        }
        _ => {}
    }
    let what = match run.outcome.as_ref().and_then(|outcome| outcome.known()) {
        Some(Outcome::Exited { code }) if *code != 0 => format!("This ended with code {code}."),
        Some(Outcome::Signaled { signal }) => format!("This was ended by signal {signal}."),
        Some(Outcome::NotStarted { .. }) => {
            let why = said().map_or_default(|why| format!(": {why}"));
            format!("This could not be started{why}.")
        }
        Some(Outcome::Unobserved) if run.server != view.server() => {
            with_note("This ended when the server was restarted.")
        }
        _ => "This ended.".to_owned(),
    };
    let how = if block.facts.can_run_again {
        " Press Enter to start it again."
    } else {
        ""
    };
    Some(what + how)
}

#[cfg(test)]
mod tests {
    use phux_record::Canvas;

    use super::{put, wrap};

    #[test]
    fn a_note_fits_where_it_is_put() {
        assert_eq!(wrap("one two three", 8), ["one two", "three"]);
        assert_eq!(wrap("one\x1b[2J\n two", 80), ["one[2J two"]);
        assert_eq!(wrap("unbelievable", 4), ["unbe"]);
        assert_eq!(wrap("a b c d e", 1).len(), 3);
        assert!(wrap("a b", 0).iter().all(String::is_empty));
        let mut canvas = Canvas::new((9, 5));
        put(&mut canvas, "one two", (5, 2), (4, 3));
        put(&mut canvas, "none", (0, 0), (4, 0));
        let cells = canvas.frame().cells.chunks(9);
        let text = |row: &[phux_core::screen::RenderedCell]| -> String {
            row.iter().map(|cell| cell.grapheme.as_str()).collect()
        };
        let lines: Vec<String> = cells.map(|row| text(row).trim_end().to_owned()).collect();
        assert_eq!(lines, ["", "", "", "     one", "     two"]);
    }
}
