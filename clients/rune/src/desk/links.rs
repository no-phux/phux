//! ⌘-click (Ctrl-click elsewhere) opens a link; holding ⌘ over one
//! underlines it and shows where it goes. A phone has no ⌘: there a tap that
//! lifts where it landed opens the link (`phone/touch.rs`). A `localhost`
//! link in another machine's pane is forwarded first (`local_forward.rs`).

use std::sync::{Arc, Mutex};

use phux_client_runtime::publication::GridFrame;
use phux_protocol::ids::ResourceId;
use rune::{Mods, Phase, PointerPress, Tx};

use super::input::selection::Held;
use super::local_forward::Open;
use super::{Desk, NoticeKind};
use crate::links::{self, Link};

#[derive(Default, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about the pointer, not states of one machine"
)]
pub struct Pointer {
    /// The link ⌘ is over, and its pane.
    pub hover: Option<(ResourceId, Link)>,
    /// Where the pointer last moved over a pane, for a ⌘ press that comes
    /// without motion.
    last: Option<(ResourceId, f32, f32)>,
    /// A ⌘-press opened a link; its drag and release go nowhere else.
    opened: bool,
    /// A phone finger came down on a link: its pane, the link, and where.
    tap: Option<(ResourceId, String, f32, f32)>,
    /// ⌘ as the last pointer or modifier event left it.
    cmd: bool,
    /// The left and right Option keys, as their own presses and releases
    /// left them: which one an Option chord was typed with.
    option: [bool; 2],
    /// Why the last opener gave up, from the thread waiting on it.
    pub(super) failed: Arc<Mutex<Option<String>>>,
    /// A selection drag autoscrolling past the grid.
    pub(super) held: Option<Held>,
    /// The context menu, while open, at its window point.
    pub menu: Option<PointerPress>,
    /// The folded strip's session menu is open.
    pub session_menu: bool,
    /// Whose the open menu is: the pane's, a tab's or a session's.
    pub menu_for: super::MenuFor,
    /// The open menu's submenu (a tab's Move to Session) is open.
    pub submenu: bool,
    /// The pane menu's Copy has a selection to take, as read when the menu
    /// opened: reading it copies the selection out, too much for a frame.
    pub selection: bool,
    /// The window's size in points, as the open menu last measured it.
    pub window: [f32; 2],
    /// The Quick Look preview ⌘Y opened, while it may still be up.
    pub(super) quick_look: Option<std::process::Child>,
    /// The pointer is at the top edge, so a hover-reveal toolbar shows.
    pub toolbar: bool,
}

impl Desk {
    pub(super) fn link_at(&self, terminal: &ResourceId, x: f32, y: f32) -> Option<Link> {
        let (frame, col, row) = self.cell_at(terminal, x, y)?;
        let link = links::at(&frame, col, row);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let link = link.or_else(|| self.handled_word(&frame, col, row));
        link.or_else(|| self.file_at(terminal, &frame, col, row))
    }

    /// The word under the cell, when a configured `[[links]]` handler takes
    /// it: a handler opts its pattern in, on any machine's pane.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn handled_word(&self, frame: &GridFrame, col: u16, row: u16) -> Option<Link> {
        let word = links::word_at(frame, col, row)?;
        self.link_handler(&word.url).is_some().then_some(word)
    }

    /// An existing file the output names, as compilers, agents and `ls`
    /// print them: a path, or a bare name in the pane's directory, spaces
    /// and all. Only a pane on this machine: another machine's path could
    /// name a local file that merely shares it.
    fn file_at(
        &self,
        terminal: &ResourceId,
        frame: &GridFrame,
        col: u16,
        row: u16,
    ) -> Option<Link> {
        let (mut link, path) = self.local_file_at(terminal, frame, col, row)?;
        link.url = url::Url::from_file_path(path).ok()?.to_string();
        Some(link)
    }

    /// The existing file the text at a cell of a pane on this machine
    /// names ([`links::path_at`]), resolved against the pane's directory.
    pub(super) fn local_file_at(
        &self,
        terminal: &ResourceId,
        frame: &GridFrame,
        col: u16,
        row: u16,
    ) -> Option<(Link, std::path::PathBuf)> {
        if self.remote(terminal) {
            return None;
        }
        let cwd = self.pane_cwd(terminal);
        let cwd = cwd.as_deref().map(std::path::Path::new);
        links::path_at(frame, col, row, |text| {
            // A URL is a link's business, and `.` or `--` names no file.
            let named = !text.contains("://") && text.chars().any(char::is_alphanumeric);
            named
                .then(|| crate::quick_look::resolve(text, cwd))
                .flatten()
        })
    }

    /// The pane's working directory, as its server last said.
    pub(super) fn pane_cwd(&self, terminal: &ResourceId) -> Option<String> {
        let topology = self.connection.topology.as_ref()?;
        topology.pane(terminal)?.cwd.clone()
    }

    /// The cell the pointer last moved over: its pane, frame and cell.
    pub(super) fn pointed(&self) -> Option<(ResourceId, Arc<GridFrame>, u16, u16)> {
        let (terminal, x, y) = self.pointer.last.clone()?;
        let (frame, col, row) = self.cell_at(&terminal, x, y)?;
        Some((terminal, frame, col, row))
    }

    fn cell_at(&self, terminal: &ResourceId, x: f32, y: f32) -> Option<(Arc<GridFrame>, u16, u16)> {
        let frame = self
            .connection
            .client
            .as_ref()?
            .acquire_view(self.view_of(terminal)?)?;
        let m = self.metrics();
        // The padding, rail and pill are not the edge cell.
        let inside = x >= 0.0
            && y >= 0.0
            && x < f32::from(frame.cols) * m.cell_w
            && y < f32::from(frame.rows) * m.cell_h;
        if !inside {
            return None;
        }
        let (col, row) = m.cell_at(x, y, frame.cols, frame.rows);
        Some((frame, col, row))
    }

    fn set_hover(&mut self, hover: Option<(ResourceId, Link)>) {
        if self.pointer.hover != hover {
            self.pointer.hover = hover;
            self.generation += 1;
        }
    }

    /// The pointer moved over a pane, `x, y` in its grid's points.
    pub fn hover(&mut self, terminal: &ResourceId, x: f32, y: f32, mods: Mods) {
        let cmd = mods.cmd;
        self.pointer.last = Some((terminal.clone(), x, y));
        self.set_cmd(cmd);
        self.report_motion(terminal, x, y, mods);
        let link = cmd.then(|| self.link_at(terminal, x, y)).flatten();
        self.set_hover(link.map(|link| (terminal.clone(), link)));
    }

    /// The pointer left a pane: nothing there is under it any more.
    pub fn pointer_left(&mut self, terminal: &ResourceId) {
        self.forget_mouse_position();
        if self
            .pointer
            .last
            .as_ref()
            .is_some_and(|(t, _, _)| t == terminal)
        {
            self.pointer.last = None;
            self.set_hover(None);
        }
    }

    /// ⌘ is down or up. Pressing it reloads the `[[links]]` handlers.
    // ponytail: a click in the few milliseconds the reload takes uses the
    // handlers from before; load at connect if that ever bites.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn set_cmd(&mut self, cmd: bool) {
        if cmd && !self.pointer.cmd && self.phone.is_none() {
            self.refresh_plugin_actions();
        }
        self.pointer.cmd = cmd;
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    const fn set_cmd(&mut self, cmd: bool) {
        self.pointer.cmd = cmd;
    }

    /// Handlers changed: find the link under a held ⌘ again.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(super) fn rehover(&mut self) {
        self.modifiers_changed(self.pointer.cmd);
    }

    /// A pane's output moved under a held ⌘: find the link again.
    pub(super) fn relink(&mut self, terminal: &ResourceId) {
        if self
            .pointer
            .last
            .as_ref()
            .is_some_and(|(t, _, _)| t == terminal)
        {
            self.modifiers_changed(self.pointer.cmd);
        }
    }

    /// ⌘ went down or up without the pointer moving.
    /// Note an Option key going down or up.
    pub(super) const fn option_key(&mut self, modifier: rune::Modifier, pressed: bool) {
        match modifier {
            rune::Modifier::AltLeft => self.pointer.option[0] = pressed,
            rune::Modifier::AltRight => self.pointer.option[1] = pressed,
            _ => {}
        }
    }

    /// Whether an Option chord typed now is Meta: Settings' choice, and
    /// for Left only or Right only, which Option key is down.
    pub(super) const fn option_sends_meta(&self) -> bool {
        let [left, right] = self.pointer.option;
        self.settings.option_as_meta.sends_meta(left, right)
    }

    pub fn modifiers_changed(&mut self, cmd: bool) {
        self.set_cmd(cmd);
        let link = match (&self.pointer.last, cmd) {
            (Some((terminal, x, y)), true) => self
                .link_at(terminal, *x, *y)
                .map(|link| (terminal.clone(), link)),
            _ => None,
        };
        self.set_hover(link);
    }

    /// Whether `terminal`'s files are on another machine: this whole window's
    /// server is, or the pane is a federated satellite's in a local window.
    pub(super) const fn remote(&self, terminal: &ResourceId) -> bool {
        self.machines.current.is_some() || terminal.host().is_some()
    }

    /// Report an opener that failed after it started.
    pub(super) fn pump_links(&mut self) -> bool {
        let failed = self.pointer.failed.lock().ok().and_then(|mut f| f.take());
        let Some(why) = failed else {
            return false;
        };
        self.say(NoticeKind::Error, why);
        true
    }

    /// Where an opener that gave up after starting says why.
    pub(super) fn opener_failed(&self) -> impl FnOnce(String) + Send + 'static {
        let failed = Arc::clone(&self.pointer.failed);
        let waker = self.waker.clone();
        move |why| {
            if let Ok(mut failed) = failed.lock() {
                *failed = Some(why);
            }
            if let Some(waker) = waker {
                waker();
            }
        }
    }

    fn open_other(&self, url: &str) -> std::io::Result<()> {
        links::open_other(url, self.opener_failed())
    }

    fn open_link(&mut self, terminal: &ResourceId, url: &str, tx: &mut Tx) {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if self.run_link_handler(terminal, url) {
            return;
        }
        if let Some(why) = links::refusal(url, self.remote(terminal)) {
            self.say(NoticeKind::Error, why);
            return;
        }
        // `localhost` in another machine's pane is that machine, and so is
        // the port a sign-in there comes back to.
        if let Some(open) = Open::asked(url).filter(|_| self.remote(terminal)) {
            self.forward_then(terminal, &open, tx);
            return;
        }
        self.open_here(url, tx);
    }

    /// Hand a link to the system.
    pub(in crate::desk) fn open_here(&mut self, url: &str, tx: &mut Tx) {
        let opened = match tx.open_url(url) {
            Err(rune::OpenUrlError::UnsupportedScheme(_)) => {
                self.open_other(url).map_err(|error| error.to_string())
            }
            other => other.map_err(|error| error.to_string()),
        };
        if let Err(error) = opened {
            self.say(NoticeKind::Error, format!("Couldn't open {url}: {error}"));
        }
    }

    /// A ⌘-press on a link opens it. True: this gesture is the link's.
    pub fn press_link(
        &mut self,
        terminal: &ResourceId,
        phase: Phase,
        x: f32,
        y: f32,
        cmd: bool,
        tx: &mut Tx,
    ) -> bool {
        if phase != Phase::Down {
            if let Some(url) = self.tapped(terminal, phase, x, y) {
                self.open_link(terminal, &url, tx);
                return true;
            }
            let opened = self.pointer.opened;
            if phase == Phase::Up {
                self.pointer.opened = false;
            }
            return opened;
        }
        // A new press; a release lost to another app ends the old one.
        self.pointer.opened = false;
        self.pointer.tap = None;
        if self.phone.is_some() && !cmd {
            let link = self.link_at(terminal, x, y);
            self.pointer.tap = link.map(|link| (terminal.clone(), link.url, x, y));
            return false;
        }
        let Some(link) = cmd.then(|| self.link_at(terminal, x, y)).flatten() else {
            return false;
        };
        self.open_link(terminal, &link.url, tx);
        self.pointer.opened = true;
        true
    }
}

impl Desk {
    /// The finger's gesture became something other than a tap.
    pub(super) fn forget_link_tap(&mut self) {
        self.pointer.tap = None;
    }
}

/// How far a finger may travel, in points, and still be a tap.
const TAP_SLOP: f32 = 8.0;

impl Desk {
    /// The link a phone tap just lifted from: the finger stayed within
    /// [`TAP_SLOP`] of where it landed on it. Travelling further makes the
    /// gesture a scroll.
    fn tapped(&mut self, terminal: &ResourceId, phase: Phase, x: f32, y: f32) -> Option<String> {
        let (on, _, x0, y0) = self.pointer.tap.as_ref()?;
        let still = on == terminal && (x - x0).hypot(y - y0) <= TAP_SLOP;
        if phase != Phase::Up {
            if !still {
                self.pointer.tap = None;
            }
            return None;
        }
        let (_, url, _, _) = self.pointer.tap.take()?;
        still.then_some(url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::test_support::window as desk;

    #[test]
    fn only_a_local_pane_in_a_local_window_opens_files_here() {
        let mut desk = desk();
        let local = ResourceId::local(1);
        let satellite = ResourceId::satellite("box:2222", 1);
        let file = "file:///tmp/nothing-here/notes.txt";
        assert_eq!(links::refusal(file, desk.remote(&local)), None);
        assert!(links::refusal(file, desk.remote(&satellite)).is_some());
        desk.machines.current = Some("mini".to_owned());
        assert!(links::refusal(file, desk.remote(&local)).is_some());
    }

    /// What clicking `url` in `pane` opens, and the notice it leaves, with
    /// the window on `machine`.
    fn click_in(
        pane: &ResourceId,
        machine: Option<&str>,
        url: &str,
    ) -> (Vec<String>, Option<String>) {
        let replica = crate::test_support::terminal::Replica::new(20, 4, 1);
        let mut desk = desk();
        desk.connection.client = Some(replica.client);
        desk.machines.current = machine.map(str::to_owned);
        let env = rune::Env::new(true, 1.0);
        let mut rt = crate::test_support::runtime(desk, crate::ui::view, (800.0, 600.0), env);
        rt.update(|d, tx| d.open_link(pane, url, tx));
        let notice = rt.state.notice.as_ref().map(|notice| notice.text.clone());
        (rt.take_url_requests(), notice)
    }

    fn click(machine: Option<&str>, url: &str) -> (Vec<String>, Option<String>) {
        click_in(&ResourceId::local(1), machine, url)
    }

    #[test]
    fn localhost_in_another_machines_pane_is_forwarded_not_opened_here() {
        let dev = "http://localhost:5173/";
        assert_eq!(click(None, dev), (vec![dev.to_owned()], None));
        assert_eq!(
            click(Some("mini"), "https://phux.sh/"),
            (vec!["https://phux.sh/".to_owned()], None)
        );
        // The test server does not forward, so nothing opens, and it says why.
        let (opened, notice) = click(Some("mini"), dev);
        assert!(opened.is_empty(), "{opened:?}");
        assert!(
            notice
                .as_deref()
                .is_some_and(|text| text.contains("localhost:5173 on mini")),
            "{notice:?}"
        );
        // A sign-in clicked there forwards the port it comes back to.
        let sign_in = "https://id.example/auth?redirect_uri=http%3A%2F%2Flocalhost%3A8085%2F";
        assert_eq!(
            click(None, sign_in),
            (vec![sign_in.to_owned()], None),
            "this machine's own pane"
        );
        let (opened, notice) = click(Some("mini"), sign_in);
        assert!(opened.is_empty(), "{opened:?}");
        assert!(
            notice
                .as_deref()
                .is_some_and(|text| text.contains("localhost:8085 on mini")),
            "{notice:?}"
        );
        // A linked machine's pane: no forward reaches it.
        let satellite = ResourceId::satellite("box:2222", 1);
        let (opened, notice) = click_in(&satellite, None, dev);
        assert!(opened.is_empty(), "{opened:?}");
        assert!(
            notice
                .as_deref()
                .is_some_and(|text| text.contains("linked behind")),
            "{notice:?}"
        );
    }

    #[test]
    fn a_phone_tap_opens_its_link_and_a_drag_does_not() {
        let mut desk = desk();
        let pane = ResourceId::local(1);
        let url = "https://phux.sh".to_owned();
        let land =
            |desk: &mut Desk| desk.pointer.tap = Some((pane.clone(), url.clone(), 40.0, 20.0));

        land(&mut desk);
        assert_eq!(desk.tapped(&pane, Phase::Move, 43.0, 22.0), None);
        assert_eq!(desk.tapped(&pane, Phase::Up, 44.0, 23.0), Some(url.clone()));
        assert_eq!(desk.tapped(&pane, Phase::Up, 44.0, 23.0), None, "once");

        land(&mut desk);
        assert_eq!(desk.tapped(&pane, Phase::Move, 80.0, 20.0), None);
        assert_eq!(desk.tapped(&pane, Phase::Up, 40.0, 20.0), None, "a drag");

        land(&mut desk);
        let other = ResourceId::local(2);
        assert_eq!(desk.tapped(&other, Phase::Up, 40.0, 20.0), None);
    }

    #[test]
    fn an_opener_that_fails_later_says_so_once() {
        let mut desk = desk();
        assert!(!desk.pump_links());
        *desk.pointer.failed.lock().expect("the lock") = Some("no handler".to_owned());
        assert!(desk.pump_links());
        let notice = desk.notice.as_ref().map(|notice| notice.text.as_str());
        assert_eq!(notice, Some("no handler"));
        assert!(!desk.pump_links());
    }
}
