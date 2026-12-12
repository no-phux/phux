//! What the system hands the app from outside it, for the window in front
//! (`desk::windows`): folders and files opened with the app (Finder's Open
//! With, a drop on the Dock icon, `open -a`), Finder's services (`services`)
//! and `AppleScript` (`scripting`), and the Dock menu's picks. A folder
//! waits until the server's sessions are known, so the one that launched the
//! app still opens; so does an `AppleScript` command.

use std::path::{Path, PathBuf};

use rune::{AppHandle, Tx};

use crate::desk::Desk;
use crate::keys::Shortcut;
use crate::palette::Target;

pub(crate) mod drop;
mod scripting;
mod services;

/// The feature's hooks: the system's handlers once the app is made, the
/// waiting folders and the Dock menu each poll.
pub(crate) struct Hooks;

impl super::Feature for Hooks {
    fn launch(&self, window: &AppHandle<Desk>) {
        #[cfg(target_os = "macos")]
        if !rune::is_headless() {
            // Before the loop starts, so the Apple event that launched the
            // app finds the command classes.
            scripting::register();
            // The services provider needs the running app.
            window.update(|_, _| services::register());
        }
        #[cfg(not(target_os = "macos"))]
        let _ = window;
    }

    fn before_poll(&self, desk: &mut Desk) -> bool {
        desk.retire_showing_scripts()
    }

    fn poll(&self, desk: &mut Desk, clock: f64, tx: &mut Tx) -> bool {
        let changed = desk.follow_opened() | desk.follow_scripts(clock, tx);
        #[cfg(target_os = "macos")]
        let changed = changed | desk.follow_check(clock);
        desk.sync_dock_menu();
        desk.sync_script_view();
        changed
    }
}

/// Where an opened folder goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum At {
    /// A new tab in the session on screen.
    Tab,
    /// A new session named after the folder (the macOS Finder service, a
    /// folder dropped on the sidebar).
    Session,
}

#[derive(Debug, Default)]
pub(crate) struct Opened {
    /// Folders waiting for the server's sessions.
    folders: Vec<(At, PathBuf)>,
    /// `AppleScript` commands waiting for the server's sessions.
    scripts: Vec<scripting::Script>,
    /// The Dock menu as last handed to the system.
    dock: Option<DockMenu>,
    /// Where a folder dragged over the window would open, while it is
    /// over the title bar, the tab row or the sidebar's sessions.
    pub(crate) hover: Option<At>,
    /// What `AppleScript` reads, as last handed to it.
    script_view: Option<scripting::View>,
    /// `--check-applescript`, until it starts.
    #[cfg(target_os = "macos")]
    check: Option<scripting::Check>,
}

/// The folder `path` stands for: itself, or the folder a file is in. Paths
/// come from other apps, so only an absolute one that is there counts.
pub(crate) fn folder_of(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() || !path.exists() {
        return None;
    }
    if path.is_dir() {
        return Some(path.to_path_buf());
    }
    path.parent().filter(|p| p.is_dir()).map(Path::to_path_buf)
}

/// The links the Dock menu's picks arrive as (`App::on_open_url`).
const DOCK: &str = "phux://dock/";

/// The palette command a Dock menu pick runs. Anyone can open a link, so
/// only these four, which create or show and never run anything given.
fn dock_command(url: &str) -> Option<Shortcut> {
    match url.strip_prefix(DOCK)? {
        "new-window" => Some(Shortcut::NewWindow),
        "new-terminal" => Some(Shortcut::NewTerminal),
        "new-session" => Some(Shortcut::NewSession),
        "inbox" => Some(Shortcut::Inbox),
        _ => None,
    }
}

/// The Dock icon's menu: a new window, tab and session, then the sessions
/// as the palette lists them, or the Inbox when there are none. Each title
/// and the session it shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DockMenu {
    pub tasks: Vec<(String, String)>,
    pub sessions: Vec<(String, String)>,
}

impl DockMenu {
    fn new(sessions: Vec<(String, String)>) -> Self {
        let task = |action: Shortcut, link: &str| {
            let title = crate::keys::command(action).map_or("", |c| c.title);
            (title.to_owned(), format!("{DOCK}{link}"))
        };
        let mut tasks = vec![
            task(Shortcut::NewWindow, "new-window"),
            task(Shortcut::NewTerminal, "new-terminal"),
            task(Shortcut::NewSession, "new-session"),
        ];
        if sessions.is_empty() {
            tasks.push(task(Shortcut::Inbox, "inbox"));
        }
        Self { tasks, sessions }
    }

    #[cfg(target_os = "macos")]
    fn jump_list(&self) -> rune::JumpList {
        let item = |(title, link): &(String, String)| rune::JumpItem::new(title, link);
        let list = self
            .tasks
            .iter()
            .map(item)
            .fold(rune::JumpList::new(), rune::JumpList::task);
        list.category("Sessions", self.sessions.iter().map(item).collect())
    }
}

/// `phux://session/NAME`, which `reveal` reads back.
fn session_link(name: &str) -> String {
    use std::fmt::Write as _;
    let mut link = String::from("phux://session/");
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            link.push(char::from(byte));
        } else {
            let _ = write!(link, "%{byte:02X}");
        }
    }
    link
}

impl Desk {
    /// Files and folders the system opened with the app: a new tab at each
    /// folder, or at the folder each file is in (`App::on_open_files`).
    pub fn open_files(&mut self, paths: &[PathBuf]) {
        for folder in paths.iter().filter_map(|path| folder_of(path)) {
            self.open_at_folder(At::Tab, folder);
        }
    }

    /// Whether a drag of `paths` from another app can open here: a folder
    /// among them (or a file's), and this Mac's server in the window, since
    /// the folder is on this Mac.
    pub(crate) fn takes_dropped(&self, paths: &[PathBuf]) -> bool {
        self.machines.current.is_none() && paths.iter().any(|path| folder_of(path).is_some())
    }

    /// Files and folders dropped where the tabs are (`At::Tab`) or the
    /// sidebar's sessions (`At::Session`): one tab or session at each
    /// folder, or at the folder a file is in, each folder once.
    pub(crate) fn open_dropped(&mut self, at: At, paths: &[PathBuf]) {
        self.features.opened.hover = None;
        if !self.takes_dropped(paths) {
            return;
        }
        let mut folders: Vec<PathBuf> = Vec::new();
        for folder in paths.iter().filter_map(|path| folder_of(path)) {
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        for folder in folders {
            self.open_at_folder(at, folder);
        }
    }

    /// Open `folder` as `at` once the server's sessions are known, and
    /// bring the window forward.
    pub(crate) fn open_at_folder(&mut self, at: At, folder: PathBuf) {
        self.features.opened.folders.push((at, folder));
        if let Some(window) = &self.machines.window {
            window.open();
        }
    }

    /// Open the folders waiting; true when there were some.
    fn follow_opened(&mut self) -> bool {
        if self.connection.topology.is_none() || self.features.opened.folders.is_empty() {
            return false;
        }
        for (at, folder) in std::mem::take(&mut self.features.opened.folders) {
            match at {
                At::Tab => self.terminal_at_folder(&folder),
                At::Session => {
                    self.session_at_folder(Some(&folder), None);
                }
            }
        }
        true
    }

    /// A link the system opened the app with: a Dock menu pick runs its
    /// palette command; anything else is `reveal`'s.
    pub fn open_from_system(&mut self, url: &str, tx: &mut Tx) {
        let Some(command) = dock_command(url) else {
            return self.open_system_link(url);
        };
        if let Some(window) = &self.machines.window {
            window.open();
        }
        // The Inbox command toggles; a pick only ever shows it.
        if command == Shortcut::Inbox && self.inbox.open {
            return;
        }
        self.menu_command(command, tx);
    }

    /// The Dock menu for what this window lists now.
    pub(crate) fn dock_menu(&self) -> DockMenu {
        let topology = self.connection.topology.as_ref();
        let sessions = crate::palette::session_items(topology, self.connection.reorder.order())
            .into_iter()
            .filter_map(|item| match item.target {
                Target::Session(name) => Some((item.title, session_link(&name))),
                _ => None,
            })
            .collect();
        DockMenu::new(sessions)
    }

    /// Whether this window may speak for the app: not the quick terminal,
    /// nor a phone. Of those that may, the one in front does.
    const fn speaks_for_app(&self) -> bool {
        self.quick.is_none() && self.phone.is_none() && self.native.is_none()
    }

    /// Keep what `AppleScript` reads current: the window in front's
    /// sessions. A window behind forgets what it handed over, so it hands
    /// its own over again once it comes to the front.
    pub(in crate::features::opened) fn sync_script_view(&mut self) {
        if !self.speaks_for_app() {
            return;
        }
        if !self.in_front() {
            self.features.opened.script_view = None;
            return;
        }
        let view = self.script_view();
        if self.features.opened.script_view.as_ref() == Some(&view) {
            return;
        }
        scripting::publish(view.clone());
        self.features.opened.script_view = Some(view);
    }

    /// Keep the Dock icon's menu current, as the window in front has it.
    /// A window behind forgets what it handed over, so it hands its own
    /// over again once it comes to the front.
    fn sync_dock_menu(&mut self) {
        if !self.speaks_for_app() {
            return;
        }
        if !self.in_front() {
            self.features.opened.dock = None;
            return;
        }
        let menu = self.dock_menu();
        if self.features.opened.dock.as_ref() == Some(&menu) {
            return;
        }
        #[cfg(target_os = "macos")]
        if !rune::is_headless() {
            rune::set_jump_list(menu.jump_list());
        }
        self.features.opened.dock = Some(menu);
    }
}

#[cfg(test)]
mod tests;
