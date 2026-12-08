//! The menu bar icon (macOS, Settings → Notifications → **Show in menu bar**,
//! `[rune] menu-bar-icon`): how many things wait on you beside it, and a
//! menu of them, your sessions, **New Session** and **Show phux**. Off by
//! default; only the main window speaks for the app.

use std::sync::{Arc, Mutex, PoisonError};

use rune::{TrayItem, Tx, Waker};

use crate::alerts::Target;
use crate::desk::Desk;

/// The feature's hooks: the picks the icon's menu queued, and the icon kept
/// to what waits, each poll.
pub(crate) struct Hooks;

impl super::Feature for Hooks {
    fn listen(&self, desk: &mut Desk, waker: &Waker) {
        desk.features.status_item.waker = Some(waker.clone());
    }

    fn poll(&self, desk: &mut Desk, _clock: f64, tx: &mut Tx) -> bool {
        desk.sync_status_item();
        desk.follow_status_item(tx)
    }
}

/// The id of the menu's pick that brings the window forward.
const SHOW: &str = "show";
/// The prefix of a waiting item's id: `wait/<index>`.
const WAIT: &str = "wait/";
/// A waiting item's title in the menu, at most this many characters.
const TITLE_CHARS: usize = 60;

/// The icon's title, tooltip and menu, and where each waiting row leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StatusMenu {
    pub title: String,
    pub tooltip: String,
    pub items: Vec<TrayItem>,
    pub waiting: Vec<Target>,
}

#[derive(Default)]
pub(crate) struct StatusItem {
    /// The menu as last handed to the system.
    shown: Option<StatusMenu>,
    /// Picks from the icon, queued on the main thread for the next poll.
    picks: Arc<Mutex<Vec<String>>>,
    waker: Option<Waker>,
    #[cfg(all(target_os = "macos", not(test)))]
    tray: Option<rune::Tray>,
}

impl std::fmt::Debug for StatusItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StatusItem")
            .field("shown", &self.shown)
            .finish_non_exhaustive()
    }
}

impl StatusItem {
    /// A pick as the icon's handler queues it.
    #[cfg(test)]
    pub(crate) fn queue(&self, id: String) {
        self.picks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(id);
        if let Some(wake) = &self.waker {
            wake();
        }
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.picks.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The menu as shown now, if the icon is up.
    #[cfg(test)]
    pub(crate) const fn shown(&self) -> Option<&StatusMenu> {
        self.shown.as_ref()
    }
}

fn clipped(title: &str) -> String {
    if title.chars().count() <= TITLE_CHARS {
        return title.to_owned();
    }
    let mut short: String = title.chars().take(TITLE_CHARS - 1).collect();
    short.push('…');
    short
}

impl Desk {
    /// Whether this window puts the icon up: the main window, with the
    /// setting on.
    pub(crate) const fn wants_status_item(&self) -> bool {
        self.settings.mac.menu_bar_icon
            && self.quick.is_none()
            && self.phone.is_none()
            && self.native.is_none()
    }

    /// The icon's menu for what this window lists now.
    pub(crate) fn status_menu(&self) -> StatusMenu {
        let alerts: Vec<_> = self
            .inbox_items()
            .iter()
            .filter_map(crate::alerts::alert)
            .collect();
        let count = alerts.len();
        let mut items: Vec<TrayItem> = alerts
            .iter()
            .enumerate()
            .map(|(i, alert)| TrayItem::action(format!("{WAIT}{i}"), clipped(&alert.title)))
            .collect();
        if items.is_empty() {
            items.push(TrayItem::action("none", "Nothing waiting").enabled(false));
        }
        let dock = self.dock_menu();
        if !dock.sessions.is_empty() {
            items.push(TrayItem::Separator);
            items.extend(
                dock.sessions
                    .iter()
                    .map(|(title, link)| TrayItem::action(link, title)),
            );
        }
        items.push(TrayItem::Separator);
        items.extend(
            dock.tasks
                .iter()
                .filter(|(_, link)| link.ends_with("new-session"))
                .map(|(title, link)| TrayItem::action(link, title)),
        );
        items.push(TrayItem::action(SHOW, "Show phux"));
        let (title, tooltip) = match count {
            0 => (String::new(), "phux: nothing waiting".to_owned()),
            n => (n.to_string(), format!("phux: {n} waiting")),
        };
        StatusMenu {
            title,
            tooltip,
            items,
            waiting: alerts.into_iter().map(|alert| alert.target).collect(),
        }
    }

    /// Put the icon up, keep it current, or take it down.
    pub(crate) fn sync_status_item(&mut self) {
        if !self.wants_status_item() {
            self.features.status_item.shown = None;
            #[cfg(all(target_os = "macos", not(test)))]
            {
                self.features.status_item.tray = None;
            }
            return;
        }
        let menu = self.status_menu();
        if self.features.status_item.shown.as_ref() == Some(&menu) {
            return;
        }
        #[cfg(all(target_os = "macos", not(test)))]
        if !rune::is_headless() && !self.show_status_item(&menu) {
            return;
        }
        self.features.status_item.shown = Some(menu);
    }

    /// Hand `menu` to the system, making the icon the first time. False
    /// when the system has no place for it.
    #[cfg(all(target_os = "macos", not(test)))]
    fn show_status_item(&mut self, menu: &StatusMenu) -> bool {
        let item = &mut self.features.status_item;
        if item.tray.is_none() {
            let picks = Arc::clone(&item.picks);
            let waker = item.waker.clone();
            let spec = rune::TraySpec::new("dev.phux.rune", "phux", glyph())
                .tooltip(&menu.tooltip)
                .menu(menu.items.clone());
            let made = rune::Tray::new(spec, move |event| {
                let id = match event {
                    rune::TrayEvent::Menu(id) => id,
                    _ => SHOW.to_owned(),
                };
                picks
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(id);
                if let Some(wake) = &waker {
                    wake();
                }
            });
            match made {
                Ok(tray) => item.tray = Some(tray),
                Err(error) => {
                    crate::diag::note(crate::diag::EVENTS, &format!("menu bar icon: {error}"));
                    return false;
                }
            }
        }
        if let Some(tray) = &item.tray {
            tray.set_menu(menu.items.clone());
            tray.set_tooltip(&menu.tooltip);
            tray.set_title(&menu.title);
        }
        true
    }

    /// Run the picks the icon's menu queued; true when there were some.
    pub(crate) fn follow_status_item(&mut self, tx: &mut Tx) -> bool {
        let picks = self.features.status_item.take();
        let picked = !picks.is_empty();
        for id in picks {
            self.status_pick(&id, tx);
        }
        picked
    }

    fn status_pick(&mut self, id: &str, tx: &mut Tx) {
        if let Some(index) = id.strip_prefix(WAIT) {
            let shown = self.features.status_item.shown.as_ref();
            let target = index
                .parse::<usize>()
                .ok()
                .and_then(|i| shown.and_then(|menu| menu.waiting.get(i)).cloned());
            if let Some(target) = target {
                self.open_alert(target);
            }
            return;
        }
        if id == SHOW {
            crate::alerts::bring_to_front();
            if let Some(window) = &self.machines.window {
                window.open();
            }
            return;
        }
        // A session or New Session: the Dock menu's links.
        self.open_from_system(id, tx);
    }
}

/// The icon: a terminal's prompt, `>_`, in a rounded frame, drawn as a
/// template so the menu bar tints it. 44 px, the bar's 22 pt at 2×.
#[cfg(all(target_os = "macos", not(test)))]
fn glyph() -> rune::TrayIcon {
    rune::TrayIcon::rgba(SIDE, SIDE, glyph_pixels()).template(true)
}

#[cfg(any(all(target_os = "macos", not(test)), test))]
const SIDE: u32 = 44;

/// The glyph's straight RGBA: black where it's drawn, clear elsewhere.
#[cfg(any(all(target_os = "macos", not(test)), test))]
fn glyph_pixels() -> Vec<u8> {
    let side = u16::try_from(SIDE).unwrap_or(44);
    (0..side)
        .flat_map(|y| (0..side).map(move |x| (f32::from(x) + 0.5, f32::from(y) + 0.5)))
        .flat_map(|(x, y)| [0, 0, 0, if inked(x, y) { 255 } else { 0 }])
        .collect()
}

/// Whether the glyph covers the pixel centred at `(x, y)`.
#[cfg(any(all(target_os = "macos", not(test)), test))]
fn inked(x: f32, y: f32) -> bool {
    // The frame: a 3 px ring round a 32 px square, its corners 7 px round.
    let (lo, hi, round) = (6.0_f32, 38.0_f32, 7.0_f32);
    let reach = |p: f32| (lo + round - p).max(p - (hi - round)).max(0.0);
    let past = reach(x).hypot(reach(y)) - round;
    let frame = (-3.0..=0.0).contains(&past);
    // The prompt, `>`: two 3 px strokes meeting at (20, 21).
    let arrow = (13.0..=20.0).contains(&x) && ((y - 21.0).abs() - (20.0 - x)).abs() <= 1.5;
    // The cursor, `_`, after it.
    let cursor = (23.0..=31.0).contains(&x) && (26.0..=29.0).contains(&y);
    frame || arrow || cursor
}

#[cfg(test)]
mod tests;
