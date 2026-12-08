//! The main window's frame across launches, and the display a new window
//! opens on (`[rune] new-window-screen`).

use crate::num;
use std::cell::{Cell, RefCell};

use phux_config_core::rune::NewWindowScreen;
use rune::prefs::Prefs;
use rune::{Align, DisplayTarget, OverlayPlacement, ScreenEdge, WindowHandle, WindowPlacement};
use serde::{Deserialize, Serialize};

const KEY: &str = "window_frame";

/// A window placed on a display, rather than restored, opens this far below
/// its top edge (clear of a menu bar), centred across it.
const FROM_TOP: f32 = 64.0;

/// The main window's size when nothing says better: a window that has only
/// ever been full screen leaves it at this.
pub(crate) const DEFAULT_SIZE: (f32, f32) = (1100.0, 720.0);

thread_local! {
    /// The main window, from its creation, for the frame its close saves.
    static MAIN: RefCell<Option<WindowHandle>> = const { RefCell::new(None) };
    /// The main window's last ordinary frame this run: what a window closed
    /// full screen or zoomed returns to.
    static WINDOWED: Cell<Option<Frame>> = const { Cell::new(None) };
}

/// Where the main window was when it closed: its content size in points and
/// its frame's top-left in physical desktop pixels, and whether it was full
/// screen or zoomed. Size and position are always the ordinary frame, the
/// one leaving full screen returns to.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct Frame {
    pub size: (f32, f32),
    pub position: (i32, i32),
    /// Older saves have neither, and reopen as an ordinary window.
    #[serde(default)]
    pub full_screen: bool,
    #[serde(default)]
    pub maximized: bool,
}

impl Frame {
    /// The frame to reopen at; none while minimized. A window full screen
    /// or zoomed keeps the ordinary frame it returns to: the system's record
    /// of it (Windows), else `windowed`, else the default size where it is.
    fn of(at: &WindowPlacement, windowed: Option<Self>) -> Option<Self> {
        if at.minimized || at.scale <= 0.0 {
            return None;
        }
        let points = |px: u32| num::narrow(f64::from(px) / at.scale);
        let sized = |(position, (w, h)): ((i32, i32), (u32, u32))| Self {
            size: (points(w), points(h)),
            position,
            full_screen: false,
            maximized: false,
        };
        let ordinary = if at.full_screen || at.maximized {
            at.restore.map(sized).or(windowed).unwrap_or(Self {
                size: DEFAULT_SIZE,
                position: at.position,
                full_screen: false,
                maximized: false,
            })
        } else {
            sized((at.position, at.content_size))
        };
        Some(Self {
            full_screen: at.full_screen,
            maximized: at.maximized && !at.full_screen,
            ..ordinary
        })
    }
}

/// The main window's placement changed: remember an ordinary frame, the one
/// a later full-screen or zoomed close saves.
pub(crate) fn placed(at: &WindowPlacement) {
    if at.full_screen || at.maximized {
        return;
    }
    if let Some(frame) = Frame::of(at, None) {
        WINDOWED.set(Some(frame));
    }
}

/// The frame the last close saved.
pub(crate) fn saved() -> Option<Frame> {
    Prefs::open(super::PREFS_ID).get(KEY)
}

impl super::Desk {
    /// Remember the main window's frame for the next launch.
    pub fn save_frame(&mut self) {
        let placement = MAIN.with_borrow(|main| main.as_ref().and_then(WindowHandle::placement));
        let windowed = WINDOWED.get().or_else(saved).map(|f| Frame {
            full_screen: false,
            maximized: false,
            ..f
        });
        if let Some(frame) = placement.as_ref().and_then(|at| Frame::of(at, windowed)) {
            let _ = self.prefs.set(KEY, &frame);
        }
    }
}

/// The main window was created: keep its handle, and move it to the main
/// display if the one it was restored to is gone.
pub(crate) fn opened(window: &WindowHandle) {
    if window.placement().is_some_and(|at| !on_display(&at)) {
        place(window, NewWindowScreen::Main);
    }
    MAIN.set(Some(window.clone()));
}

/// Open centred near the top of the display `screen` names. `Current` keeps
/// the restored position.
pub(crate) fn place(window: &WindowHandle, screen: NewWindowScreen) {
    let display = match screen {
        NewWindowScreen::Current => return,
        NewWindowScreen::Mouse => DisplayTarget::UnderPointer,
        NewWindowScreen::Main => DisplayTarget::Primary,
    };
    let at = OverlayPlacement::Edge {
        edge: ScreenEdge::Top,
        margin: FROM_TOP,
        align: Align::Center,
        inset: 0.0,
    };
    window.place(display, at);
}

/// Whether the window's middle is on the display it reports; a window
/// restored to a display that is gone is on none.
fn on_display(at: &WindowPlacement) -> bool {
    let Some(((x, y), (w, h))) = at.display else {
        return false;
    };
    let half = |px: u32| i64::from(px / 2);
    let middle = (
        i64::from(at.position.0) + half(at.content_size.0),
        i64::from(at.position.1) + half(at.content_size.1),
    );
    let (x, y) = (i64::from(x), i64::from(y));
    (x..x + i64::from(w)).contains(&middle.0) && (y..y + i64::from(h)).contains(&middle.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(position: (i32, i32), display: Option<((i32, i32), (u32, u32))>) -> WindowPlacement {
        WindowPlacement {
            position,
            content_size: (2200, 1440),
            scale: 2.0,
            display,
            ..WindowPlacement::default()
        }
    }

    #[test]
    fn a_frame_is_saved_in_points_and_found_off_a_display_that_is_gone() {
        let display = Some(((0, 0), (5120, 2880)));
        let frame = Frame::of(&at((100, 80), display), None).expect("a frame");
        assert_eq!(frame, windowed((100, 80)));
        assert!(on_display(&at((100, 80), display)));
        // Restored to a display left of this one that is unplugged.
        assert!(!on_display(&at((-3000, 80), display)));
        assert!(!on_display(&at((100, 80), None)));
        let minimized = WindowPlacement {
            minimized: true,
            ..at((0, 0), display)
        };
        assert_eq!(Frame::of(&minimized, None), None);
    }

    fn windowed(position: (i32, i32)) -> Frame {
        Frame {
            size: (1100.0, 720.0),
            position,
            full_screen: false,
            maximized: false,
        }
    }

    #[test]
    fn a_full_screen_close_reopens_full_screen_over_its_ordinary_frame() {
        let full = WindowPlacement {
            full_screen: true,
            ..at((0, 0), None)
        };
        // Windows keeps the ordinary frame itself.
        let restored = WindowPlacement {
            restore: Some(((100, 80), (2200, 1440))),
            ..full
        };
        let frame = Frame::of(&restored, None).expect("a frame");
        assert_eq!(
            frame,
            Frame {
                full_screen: true,
                ..windowed((100, 80))
            }
        );
        // macOS doesn't: the frame this run last saw it at.
        let seen = Frame::of(&full, Some(windowed((40, 30)))).expect("a frame");
        assert_eq!((seen.position, seen.full_screen), ((40, 30), true));
        // Never ordinary: the default size where it is.
        let never = Frame::of(&full, None).expect("a frame");
        assert_eq!((never.size, never.full_screen), (DEFAULT_SIZE, true));
        let zoomed = WindowPlacement {
            maximized: true,
            ..at((0, 0), None)
        };
        let frame = Frame::of(&zoomed, Some(windowed((40, 30)))).expect("a frame");
        assert_eq!((frame.position, frame.maximized), ((40, 30), true));
    }

    #[test]
    fn an_older_save_reopens_as_an_ordinary_window() {
        let old = r#"{"size":[1100.0,720.0],"position":[100,80]}"#;
        let frame: Frame = serde_json::from_str(old).expect("parses");
        assert_eq!(frame, windowed((100, 80)));
    }
}
