//! Helpers shared by the crate's tests: key events and rendered overlays.

use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};
use phux_protocol::input::mouse::{MouseAction, MouseButton, MouseEvent};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::render::chrome::status_bar::widgets::WindowInfo;
use crate::render::overlay::{OverlayCommand, RenderOverlay};

/// A press of `key` holding `mods`, producing `text`.
pub(crate) fn key_event(key: PhysicalKey, mods: ModSet, text: Option<&str>) -> KeyEvent {
    KeyEvent {
        action: KeyAction::Press,
        key,
        mods,
        consumed_mods: ModSet::empty(),
        composing: false,
        text: text.map(ToOwned::to_owned),
        unshifted_codepoint: None,
    }
}

/// A bare press of `key`: no modifiers, no text.
pub(crate) fn press(key: PhysicalKey) -> KeyEvent {
    key_event(key, ModSet::empty(), None)
}

/// An unmodified press of `key` producing `text`.
pub(crate) fn press_text(key: PhysicalKey, text: Option<&str>) -> KeyEvent {
    key_event(key, ModSet::empty(), text)
}

/// A press of `key` holding `mods`, with no text.
pub(crate) fn press_mods(key: PhysicalKey, mods: ModSet) -> KeyEvent {
    key_event(key, mods, None)
}

/// An unmodified mouse event at cell (`x`, `y`).
pub(crate) fn mouse_event(action: MouseAction, button: MouseButton, x: u16, y: u16) -> MouseEvent {
    MouseEvent {
        action,
        button,
        mods: ModSet::empty(),
        x: f64::from(x),
        y: f64::from(y),
    }
}

/// A left click on cell `at`: the press is inert, the release is the answer.
pub(crate) fn click(overlay: &mut dyn RenderOverlay, (x, y): (u16, u16)) -> OverlayCommand {
    let press = mouse_event(MouseAction::Press, MouseButton::Left, x, y);
    assert_eq!(overlay.handle_mouse(&press), OverlayCommand::Stay);
    overlay.handle_mouse(&mouse_event(MouseAction::Release, MouseButton::Left, x, y))
}

/// A window named `name`, active or not, with nothing else set.
pub(crate) fn window(name: &str, active: bool) -> WindowInfo {
    WindowInfo {
        name: name.to_owned(),
        active,
        ..WindowInfo::default()
    }
}

/// `overlay` rendered into a `cols x rows` buffer, one trimmed line per row.
pub(crate) fn rendered(overlay: &dyn RenderOverlay, cols: u16, rows: u16) -> String {
    let area = Rect::new(0, 0, cols, rows);
    let mut buf = Buffer::empty(area);
    overlay.render(area, &mut buf);
    let mut out = String::new();
    for y in 0..rows {
        let row: String = (0..cols).map(|x| buf[(x, y)].symbol()).collect();
        out.push_str(row.trim_end());
        out.push('\n');
    }
    out
}

/// `s` with every CSI sequence removed, so content assertions cannot match
/// control bytes.
pub(crate) fn strip_csi(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for n in chars.by_ref() {
                if ('@'..='~').contains(&n) {
                    break;
                }
            }
        } else if c != '\x1b' {
            out.push(c);
        }
    }
    out
}

/// A fresh session kernel on the synthesized VT/raw profile.
pub(crate) fn kernel()
-> phux_client_core::session::SessionKernel<phux_client_core::engine::ghostty::GhosttyAdapter> {
    phux_client_core::session::SessionKernel::new(
        phux_client_core::engine::ghostty::GhosttyAdapter::new(
            phux_protocol::BootstrapLimits::default(),
        ),
        phux_protocol::BootstrapProfile::SynthesizedVtRaw,
    )
}

/// An in-memory tracing sink: hand clones to a subscriber's writer and read
/// what it logged with [`LogBuf::text`].
#[derive(Clone, Default)]
pub(crate) struct LogBuf(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for LogBuf {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("log lock").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogBuf {
    type Writer = Self;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

impl LogBuf {
    /// Everything logged so far.
    pub(crate) fn text(&self) -> String {
        String::from_utf8(self.0.lock().expect("log lock").clone()).expect("utf8 log")
    }
}
