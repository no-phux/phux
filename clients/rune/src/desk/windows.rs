//! The app's ordinary windows: the main one, and each New Window opens.
//!
//! Every window has its own [`Desk`], connection, frame and focus; the
//! server serves each as its own client. What the system addresses to the
//! app rather than to a window (an `AppleScript` command, a Finder service,
//! a Dock menu pick, a folder opened with the app) goes to the window in
//! front, which this registry follows from focus. The main window alone
//! posts notifications and remembers its frame, and it outlives the others:
//! closing it only hides it while another window is open.

use std::cell::{Cell, RefCell};

use phux_config_core::rune::NewWindowScreen;
use rune::{AppHandle, Tx, Waker, WindowHandle, WindowSpec};

use super::{Desk, window_frame};
use crate::launch::Resolved;

/// The main window's key, as Rune names it.
pub(crate) const MAIN: &str = "main";

/// A registered window: its key, its app, and its native window once open.
struct Entry {
    key: String,
    app: AppHandle<Desk>,
    window: Option<WindowHandle>,
}

thread_local! {
    /// The windows, the most recently focused first. Rune's loop is the
    /// one thread that touches them.
    static WINDOWS: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
    /// How many New Windows this run opened, for each one's key.
    static OPENED: Cell<u32> = const { Cell::new(0) };
}

/// Take a window in, behind those already open.
pub(crate) fn register(key: &str, app: AppHandle<Desk>) {
    WINDOWS.with_borrow_mut(|windows| {
        windows.retain(|entry| entry.key != key);
        windows.push(Entry {
            key: key.to_owned(),
            app,
            window: None,
        });
    });
}

/// The native window of `key`, once Rune made it.
pub(crate) fn placed(key: &str, window: WindowHandle) {
    WINDOWS.with_borrow_mut(|windows| {
        let at = windows.iter().position(|entry| entry.key == key);
        if let Some(at) = at {
            windows[at].window = Some(window);
        }
    });
}

/// `key`'s native window.
pub(crate) fn window(key: &str) -> Option<WindowHandle> {
    WINDOWS.with_borrow(|windows| {
        let entry = windows.iter().find(|entry| entry.key == key)?;
        entry.window.clone()
    })
}

/// `key` took focus: it is in front now.
fn bring_front(key: &str) {
    WINDOWS.with_borrow_mut(|windows| {
        let at = windows.iter().position(|entry| entry.key == key);
        if let Some(at) = at {
            windows[..=at].rotate_right(1);
        }
    });
}

/// `key` closed for good.
fn closed(key: &str) {
    WINDOWS.with_borrow_mut(|windows| windows.retain(|entry| entry.key != key));
}

/// The index of the window in front: the most recently focused one on
/// screen, else the most recently focused.
fn front_index(windows: &[Entry]) -> Option<usize> {
    windows
        .iter()
        .position(|entry| entry.app.is_visible())
        .or_else(|| (!windows.is_empty()).then_some(0))
}

/// The window in front, which what the system hands the app goes to.
#[cfg_attr(
    not(target_os = "macos"),
    allow(dead_code, reason = "only the Mac hands the app scripts and services")
)]
pub(crate) fn front() -> Option<AppHandle<Desk>> {
    WINDOWS.with_borrow(|windows| Some(windows[front_index(windows)?].app.clone()))
}

/// Whether `key` is the window in front; with none registered, any is.
fn is_front(key: &str) -> bool {
    WINDOWS.with_borrow(|windows| front_index(windows).is_none_or(|at| windows[at].key == key))
}

/// The window in front when it is another than `key`.
fn front_other(key: &str) -> Option<AppHandle<Desk>> {
    WINDOWS.with_borrow(|windows| {
        let entry = &windows[front_index(windows)?];
        (entry.key != key).then(|| entry.app.clone())
    })
}

/// Whether a window other than `key` is on screen.
fn others_open(key: &str) -> bool {
    WINDOWS.with_borrow(|windows| {
        windows
            .iter()
            .any(|entry| entry.key != key && entry.app.is_visible())
    })
}

/// A key no window of this run has had.
fn next_key() -> String {
    let n = OPENED.get() + 1;
    OPENED.set(n);
    format!("window-{}", n + 1)
}

impl Desk {
    /// This window's key in the registry.
    pub(crate) fn window_key(&self) -> &str {
        self.machines.extra.as_deref().unwrap_or(MAIN)
    }

    /// Whether this is the main window, which keeps the run's one-per-app
    /// duties: the updater, notifications and the Dock's badge. The quick
    /// terminal and every New Window leave them to it, so nothing runs or
    /// posts twice.
    pub(crate) const fn is_main(&self) -> bool {
        self.quick.is_none() && self.machines.extra.is_none()
    }

    /// Whether this window posts the app's notifications and counts the
    /// Dock's badge: the main window, so no alert is posted twice.
    pub(crate) const fn posts_alerts(&self) -> bool {
        self.is_main()
    }

    /// Hear notification clicks, in the window that posts them only: the
    /// system keeps one listener, and a later window's would take it over.
    pub(super) fn listen_alerts(&self, waker: &Waker) {
        if self.posts_alerts() {
            self.inbox.alerts.listen(waker.clone());
        }
    }

    /// Whether this window speaks for the app in the Dock's menu: the one
    /// in front.
    pub(crate) fn in_front(&self) -> bool {
        is_front(self.window_key())
    }

    /// Run `act` in the window in front: this one, or another a hop away.
    pub(crate) fn for_front(
        &mut self,
        tx: &mut Tx,
        act: impl FnOnce(&mut Self, &mut Tx) + Send + 'static,
    ) {
        match front_other(self.window_key()) {
            Some(front) => front.update(act),
            None => act(self, tx),
        }
    }

    /// `App::on_focus` for an ordinary window.
    pub fn window_focus(&mut self, focused: bool) {
        if focused {
            bring_front(self.window_key());
        }
        self.focus_changed(focused);
    }

    /// Whether closing this window ends the app: it is the main one, no
    /// other window is on screen, and the quick terminal's chord isn't
    /// keeping the app for itself.
    const fn quits_at_close(&self, others_open: bool) -> bool {
        self.machines.extra.is_none() && !others_open && !self.keeps_running()
    }

    /// `App::on_close` for an ordinary window. Another window closes for
    /// good, and when it was the last on screen, the main window's rule
    /// decides whether the app goes too.
    pub fn window_closed(&mut self, tx: &mut Tx) {
        self.save_frame();
        self.cancel_screenshot();
        let others = others_open(self.window_key());
        if self.quits_at_close(others) {
            tx.quit();
        }
        let Some(key) = self.machines.extra.clone() else {
            return;
        };
        self.flush_closed_tabs();
        self.send_held_answer();
        closed(&key);
        if !others && let Some(main) = main_app() {
            main.update(|main, tx| {
                if main.quits_at_close(others_open(MAIN)) {
                    tx.quit();
                }
            });
        }
    }

    /// New Window: another window on this one's machine, showing a new
    /// session there, a step down and right of this one, or on the display
    /// `new-window-screen` names.
    pub(crate) fn new_window(&mut self) {
        if self.phone.is_some() || self.native.is_some() {
            return;
        }
        let key = next_key();
        let frame = window(self.window_key())
            .and_then(|window| window.placement())
            .and_then(|at| window_frame::cascade(&at));
        let size = frame.map_or(crate::DESKTOP_SIZE, |frame| frame.size);
        let screen = self.file.new_window_screen.unwrap_or_default();
        let position = frame
            .filter(|_| screen == NewWindowScreen::Current)
            .map(|frame| frame.position);
        let opening = Opening {
            launch: self.launch.clone(),
            machine: self.machines.current.clone(),
            session: self.fresh_session_name(None),
            key: key.clone(),
            size,
        };
        let keys = &self.features.keys;
        let app = crate::extra_window(size, position, keys, move |me| {
            Self::extra_window(opening, me)
        });
        register(&key, app.handle());
        let window = rune::open_window(WindowSpec::from_app(key.clone(), app));
        window_frame::place(&window, screen);
        placed(&key, window);
    }

    /// The state of a window New Window opened, made as it starts.
    fn extra_window(opening: Opening, me: AppHandle<Self>) -> Self {
        let mut desk = Self::open(&opening.launch, opening.machine);
        desk.launch.session = Some(opening.session);
        desk.machines.makes_session = true;
        desk.machines.extra = Some(opening.key);
        let zoom = desk.ui_zoom();
        desk.window_laid_out([opening.size.0 / zoom, opening.size.1 / zoom]);
        desk.machines.window = Some(me.clone());
        desk.onboarding.dock.window = Some(me);
        desk
    }
}

/// What a New Window starts from: the window it came from's server and
/// machine, the session it makes, its key and its size in points.
struct Opening {
    launch: Resolved,
    machine: Option<String>,
    session: String,
    key: String,
    size: (f32, f32),
}

/// The main window's app.
fn main_app() -> Option<AppHandle<Desk>> {
    WINDOWS.with_borrow(|windows| {
        let entry = windows.iter().find(|entry| entry.key == MAIN)?;
        Some(entry.app.clone())
    })
}

#[cfg(test)]
mod tests;
