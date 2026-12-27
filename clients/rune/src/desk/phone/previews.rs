//! The last picture of each session the phone has seen, so the switcher
//! and a swipe between sessions show a real, coloured screen at once
//! instead of a loading state. Each picture is a [`GridFrame`], drawn by
//! the grid's own cell renderer: the live frame of a session being left,
//! or a read-only `GET_SCREEN` the switcher asked for. It lives on the
//! phone, not the switcher, so it outlives the switcher closing.

use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::Instant;

use phux_client_core::grid::{
    CELL_BLINK, CELL_BOLD, CELL_FAINT, CELL_INVERSE, CELL_INVISIBLE, CELL_ITALIC, CELL_OVERLINE,
    CELL_STRIKETHROUGH, COLOR_KIND_DEFAULT, COLOR_KIND_PALETTE, COLOR_KIND_RGB,
};
use phux_client_runtime::control::SessionDescriptor;
use phux_client_runtime::publication::GridFrame;
use phux_protocol::ids::{ResourceId, SessionKey};

use super::super::{Desk, Shown};

mod ask;
pub(crate) mod screen;

pub(crate) use ask::{LOADING_DELAY, Picture};

/// Sessions kept: the few a person moves between, the oldest let go.
const KEPT: usize = 8;

/// A session by what outlives a reconnect: its persistent key, else its
/// name, on one server.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PreviewKey {
    namespace: u64,
    session: Named,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Named {
    Key(SessionKey),
    Name(String),
}

impl PreviewKey {
    pub(crate) fn of(namespace: u64, session: &SessionDescriptor) -> Self {
        let session = session
            .key
            .map_or_else(|| Named::Name(session.name.clone()), Named::Key);
        Self { namespace, session }
    }

    #[cfg(feature = "line2")]
    pub(crate) const fn keyed(namespace: u64, key: SessionKey) -> Self {
        let session = Named::Key(key);
        Self { namespace, session }
    }

    /// Whether `session` is the one this names.
    pub(crate) fn names(&self, session: &SessionDescriptor) -> bool {
        match &self.session {
            Named::Key(key) => session.key.as_ref() == Some(key),
            Named::Name(name) => session.key.is_none() && session.name == *name,
        }
    }
}

/// One session's picture.
#[derive(Clone, Debug)]
pub(crate) struct Preview {
    pub(crate) frame: Arc<GridFrame>,
    /// The last row worth showing: the cursor's, or the last with words
    /// below it. The picture is anchored there.
    pub(crate) anchor: u16,
    /// What it shows, hashed: a changed picture crossfades in, the same
    /// one holds still.
    pub(crate) revision: u64,
}

impl Preview {
    pub(crate) fn new(frame: Arc<GridFrame>) -> Self {
        Self {
            anchor: anchor(&frame),
            revision: revision(&frame),
            frame,
        }
    }

    /// The grid on screen, which changes in place: no revision to tell.
    pub(crate) fn live(frame: Arc<GridFrame>) -> Self {
        Self {
            anchor: anchor(&frame),
            revision: 0,
            frame,
        }
    }
}

/// A screen read out for a session: its request, the session and the
/// terminal it reads.
#[derive(Clone, Debug)]
struct Asked {
    id: u32,
    key: PreviewKey,
    terminal: ResourceId,
}

/// The pictures, the most recent first.
#[derive(Clone, Debug, Default)]
pub(crate) struct Previews {
    kept: VecDeque<(PreviewKey, Preview, Instant)>,
    asked: VecDeque<Asked>,
}

impl Previews {
    pub(crate) fn get(&self, key: &PreviewKey) -> Option<&Preview> {
        self.kept.iter().find(|(k, ..)| k == key).map(|(_, p, _)| p)
    }

    /// Keep `preview` for `key`, the most recent. A picture showing what
    /// the kept one shows keeps the kept one, so nothing redraws.
    pub(crate) fn put(&mut self, key: PreviewKey, preview: Preview) {
        let at = self.kept.iter().position(|(k, ..)| *k == key);
        let kept = at.and_then(|at| self.kept.remove(at));
        let preview = match kept {
            Some((_, old, _)) if old.revision == preview.revision => old,
            _ => preview,
        };
        self.kept.push_front((key, preview, Instant::now()));
        self.kept.truncate(KEPT);
    }

    /// `key`'s picture is the most recent, as a session just chosen is.
    pub(crate) fn touch(&mut self, key: &PreviewKey) {
        if let Some(at) = self.kept.iter().position(|(k, ..)| k == key)
            && let Some((key, preview, _)) = self.kept.remove(at)
        {
            self.kept.push_front((key, preview, Instant::now()));
        }
    }

    fn ask(&mut self, id: u32, key: PreviewKey, terminal: ResourceId) {
        self.asked.push_front(Asked { id, key, terminal });
        self.asked.truncate(KEPT);
    }

    /// Whether a read of `key`'s screen is out.
    fn asking(&self, key: &PreviewKey) -> bool {
        self.asked.iter().any(|asked| asked.key == *key)
    }

    /// The read `id` came back: whose, and of which terminal.
    fn answered(&mut self, id: u32) -> Option<(PreviewKey, ResourceId)> {
        let at = self.asked.iter().position(|asked| asked.id == id)?;
        let asked = self.asked.remove(at)?;
        Some((asked.key, asked.terminal))
    }

    /// A new connection answers nothing the old one was asked.
    pub(crate) fn forget_asked(&mut self) {
        self.asked.clear();
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.kept.len()
    }
}

impl Desk {
    /// The last picture of `session` this phone saw, if any: what the
    /// switcher and a swipe show while the live grid is on its way.
    pub(crate) fn cached_session_preview(&self, session: &SessionDescriptor) -> Option<&Preview> {
        let key = PreviewKey::of(self.connection.namespace(), session);
        self.phone.as_ref()?.previews.get(&key)
    }

    pub(super) fn preview_key(&self, session: &SessionDescriptor) -> PreviewKey {
        PreviewKey::of(self.connection.namespace(), session)
    }

    pub(super) fn keep_preview(&mut self, key: PreviewKey, frame: Arc<GridFrame>) {
        if let Some(phone) = self.phone.as_mut() {
            phone.previews.put(key, Preview::new(frame));
        }
    }

    /// The shown terminal's live frame, when it has one.
    pub(crate) fn shown_frame(&self) -> Option<Arc<GridFrame>> {
        let shown = self.connection.shown.as_ref()?;
        self.connection.client.as_ref()?.acquire_view(shown.view?)
    }

    /// The selected session's picture, from its live frame: kept as it
    /// is now, before a switch takes it off screen.
    pub(super) fn keep_current_preview(&mut self) {
        #[cfg(feature = "line2")]
        if self.shows_two() {
            return self.keep_picture_of_two();
        }
        let Some(frame) = self.shown_frame() else {
            return;
        };
        let name = self.selected_session_name();
        let topology = self.connection.topology.as_ref();
        let session = name.and_then(|name| topology?.session_named(&name));
        if let Some(key) = session.map(|s| self.preview_key(s)) {
            self.keep_preview(key, frame);
        }
    }

    /// `old` leaves the screen for `target`: when that leaves its session,
    /// the session's last frame is kept, to show while it is away.
    pub(in crate::desk) fn remember_leaving(&mut self, old: &Shown, target: &ResourceId) {
        if self.phone.is_none() {
            return;
        }
        let Some(topology) = self.connection.topology.as_ref() else {
            return;
        };
        let session_of = |id: &ResourceId| {
            (topology.panes.iter())
                .find(|pane| pane.terminal_id == *id)
                .map(|pane| pane.session_id)
        };
        let Some(left) = session_of(&old.resource) else {
            return;
        };
        if session_of(target) == Some(left) {
            return;
        }
        let Some(session) = topology.session(left) else {
            return;
        };
        let key = self.preview_key(session);
        let frame = old
            .view
            .and_then(|view| self.connection.client.as_ref()?.acquire_view(view));
        if let Some(frame) = frame {
            self.keep_preview(key, frame);
        }
    }
}

/// The cursor's row while it shows, else the last row with words, so a
/// prompt under its output and a full-screen program both anchor well.
fn anchor(frame: &GridFrame) -> u16 {
    let cols = usize::from(frame.cols.max(1));
    let rows = frame.buffer.cells.len() / cols;
    let worded = (0..rows)
        .rposition(|row| {
            (row * cols..(row + 1) * cols).any(|at| !blank(frame.buffer.cell_text(at)))
        })
        .and_then(|row| u16::try_from(row).ok())
        .unwrap_or(0);
    let cursor = if frame.cursor.visible {
        frame.cursor.row
    } else {
        0
    };
    worded.max(cursor).min(frame.rows.saturating_sub(1))
}

/// A cell's text shows nothing: empty, or a space. A live terminal keeps a
/// typed space as one; a screen read back leaves the cell empty.
fn blank(text: &[u8]) -> bool {
    text.iter().all(u8::is_ascii_whitespace)
}

/// The words and styles a frame shows, hashed: a live frame and the same
/// screen read back hash alike, a typed space and an empty cell the same.
fn revision(frame: &GridFrame) -> u64 {
    const STYLE: u32 = CELL_BOLD
        | CELL_ITALIC
        | CELL_FAINT
        | CELL_BLINK
        | CELL_INVERSE
        | CELL_INVISIBLE
        | CELL_STRIKETHROUGH
        | CELL_OVERLINE;
    let mut state = std::collections::hash_map::DefaultHasher::new();
    (frame.cols, frame.rows).hash(&mut state);
    let buffer = &frame.buffer;
    for (index, cell) in buffer.cells.iter().enumerate() {
        let meta = buffer.metadata.get(index).copied().unwrap_or_default();
        let text = buffer.cell_text(index);
        (if blank(text) { &[][..] } else { text }).hash(&mut state);
        (cell.flags & STYLE, cell.underline > 0).hash(&mut state);
        let fg = [cell.foreground_r, cell.foreground_g, cell.foreground_b];
        let bg = [cell.background_r, cell.background_g, cell.background_b];
        ink(meta.foreground_kind, meta.foreground_palette_index, fg).hash(&mut state);
        ink(meta.background_kind, meta.background_palette_index, bg).hash(&mut state);
    }
    state.finish()
}

/// A colour by its provenance: a default has no value of its own.
const fn ink(kind: u8, index: u8, rgb: [u8; 3]) -> (u8, [u8; 3]) {
    match kind {
        COLOR_KIND_DEFAULT => (COLOR_KIND_DEFAULT, [0; 3]),
        COLOR_KIND_PALETTE => (COLOR_KIND_PALETTE, [index, 0, 0]),
        COLOR_KIND_RGB => (COLOR_KIND_RGB, rgb),
        other => (other, [0; 3]),
    }
}

/// `frame` as a live terminal holds it: every empty cell a typed space,
/// as a shell's prompt or a program that paints its whole screen leaves
/// it.
#[cfg(test)]
pub(crate) fn typed_spaces(frame: Arc<GridFrame>) -> Arc<GridFrame> {
    let mut frame = Arc::try_unwrap(frame).expect("a frame of its own");
    let buffer = &mut frame.buffer;
    for cell in &mut buffer.cells {
        if cell.utf8_len == 0 && cell.wide != 2 {
            cell.utf8_offset = u32::try_from(buffer.utf8.len()).unwrap_or(u32::MAX);
            cell.utf8_len = 1;
            buffer.utf8.push(b' ');
        }
    }
    Arc::new(frame)
}

#[cfg(test)]
mod tests;
