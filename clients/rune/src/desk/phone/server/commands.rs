//! The command menu over a computer of protocol 2: what can be done there,
//! where one can go, and its pages. What a command does to the app itself is
//! the same for both versions.

use phux_client::blocks::forward::Ports;
use phux_client_core::blocks::{SessionLine, rows, title};
use phux_client_runtime::local_forward::Open;
use phux_core::SessionKey;
use phux_core::block::{BlockKey, CloseTarget};
use rune::Tx;

use super::OnPhone;
use crate::desk::Desk;
use crate::desk::phone::navigation::Verb;
use crate::keys::Shortcut;
use crate::palette::{self, Item, Target};
use crate::server::{Server, is_listed};

/// The commands, in the order a phone reaches for them.
const COMMANDS: [Shortcut; 23] = [
    Shortcut::NewTerminal,
    Shortcut::Paste,
    Shortcut::Find,
    Shortcut::SwitchSession,
    Shortcut::ZoomIn,
    Shortcut::ZoomOut,
    Shortcut::ZoomReset,
    Shortcut::Settings,
    Shortcut::Machines,
    Shortcut::Inbox,
    Shortcut::ScrollToBottom,
    Shortcut::NextTab,
    Shortcut::PreviousTab,
    Shortcut::SplitRight,
    Shortcut::SplitDown,
    Shortcut::NewSession,
    Shortcut::RenameTab,
    Shortcut::RenameSession,
    Shortcut::CloseTerminal,
    Shortcut::CloseTab,
    Shortcut::CloseSession,
    Shortcut::ChangeTheme,
    Shortcut::CopyDiagnostics,
];

impl Server {
    /// Where one can go: what is in the session on screen, then the others.
    fn places(&self) -> Vec<Item> {
        let here = self.session();
        let blocks = self.look(|view, _| {
            let rows = rows(view).into_iter();
            let item = |block| Item {
                title: title(view, block),
                detail: view.session().name.clone(),
                kind: "terminal",
                target: Target::OnServer(view.session().key, Some(block)),
            };
            rows.map(|row| item(row.block)).collect()
        });
        let sessions = self.computer.records(|records| {
            let host = records.host()?;
            let lines = host.sessions().into_iter();
            let others =
                lines.filter(|line| is_listed(host, line) && Some(line.session.key) != here);
            Some(others.map(session_item).collect::<Vec<_>>())
        });
        let blocks: Vec<Item> = blocks.unwrap_or_default();
        blocks
            .into_iter()
            .chain(sessions.unwrap_or_default())
            .collect()
    }
}

fn session_item(line: &SessionLine) -> Item {
    Item {
        title: line.session.name.clone(),
        detail: phux_design::plural("count.panes", line.blocks.into()).unwrap_or_default(),
        kind: "session",
        target: Target::OnServer(line.session.key, None),
    }
}

impl OnPhone {
    /// The pages that can be opened, and the ports that are had here.
    fn pages(&self) -> Vec<Item> {
        let page = |(port, who): (u16, String)| Item {
            title: format!("Open localhost:{port}"),
            detail: who,
            kind: "page",
            target: Target::Page(port),
        };
        let running = self.ports.as_ref().map_or_default(Ports::list);
        let stops = running.iter().map(|forward| Item {
            title: format!(
                "Forwarding localhost:{} → {}:{}",
                forward.local.port(),
                self.server.name,
                forward.remote.port
            ),
            detail: "stop".to_owned(),
            kind: "forward",
            target: Target::StopForward(forward.local),
        });
        let pages = self.server.pages().into_iter().map(page);
        pages.chain(stops).collect()
    }
}

impl Desk {
    /// What the command menu has while a computer over protocol 2 is on the
    /// screen.
    pub(in crate::desk) fn items_on_server(&self) -> Option<Vec<Item>> {
        let on = self.on_server()?;
        let native = self.native.is_some();
        let (mut first, rest) = palette::phone::commands(&COMMANDS, native);
        first.extend(on.server.places());
        first.extend(on.pages());
        first.extend(rest);
        first.extend(palette::theme_items());
        Some(first)
    }

    /// The menu opens: see which pages there are.
    pub(in crate::desk) fn ask_pages_of_server(&mut self) {
        if self.shows_server()
            && let Some(on) = self.phone.server_mut()
        {
            on.server.ask_pages();
        }
    }

    /// Whether a row waits for the person.
    pub(in crate::desk) fn waits_on_server(&self, session: SessionKey, block: BlockKey) -> bool {
        let waits = self.server().and_then(|server| {
            server.computer.records(|records| {
                let live = records.session(session)?.live_of(block)?;
                Some(!live.asks.is_empty())
            })
        });
        waits.unwrap_or(false)
    }

    /// Do what a row of the menu says. Some: it is not about that computer.
    pub(in crate::desk) fn run_on_server(&mut self, target: Target, tx: &mut Tx) -> Option<Target> {
        if !self.shows_server() {
            return Some(target);
        }
        match target {
            Target::OnServer(session, None) => self.open_session_of_server(session),
            Target::OnServer(session, Some(block)) => self.open_block_of_server(session, block),
            Target::Page(port) => {
                if let Some(open) = Open::asked(&format!("http://localhost:{port}/")) {
                    self.open_page_of_server(&open, tx);
                }
            }
            Target::StopForward(local) => self.stop_port_of_server(local),
            Target::NewSession(name) => self.make_session_on_server(&name),
            Target::RunInTab(line) => self.run_line_on_server(&line),
            target => return Some(target),
        }
        None
    }

    fn run_line_on_server(&mut self, line: &str) {
        let on = self.phone.server_mut();
        if let Some(on) = on.filter(|on| !on.server.is_making()) {
            on.server
                .run_in_tab(crate::desk::tabs::shell_then_stay(line));
        }
    }

    /// Do a command that is about sessions, tabs or blocks. False: it is
    /// about something else, and does the same as over 1.x.
    pub(in crate::desk) fn command_on_server(&mut self, action: Shortcut) -> bool {
        let Some(server) = self.server() else {
            return false;
        };
        let whole = server.session().map(CloseTarget::Session);
        let tab = server.tab().map(CloseTarget::Tab);
        let block = server
            .pane
            .as_ref()
            .map(|pane| CloseTarget::Block(pane.block));
        let (verb, thing) = match action {
            Shortcut::NewTerminal => (Verb::NewPane, whole),
            Shortcut::SplitRight => (Verb::SplitRight, block),
            Shortcut::SplitDown => (Verb::SplitDown, block),
            Shortcut::RenameTab => (Verb::Rename, tab),
            Shortcut::RenameSession => (Verb::Rename, whole),
            Shortcut::CloseTerminal => (Verb::Close, block),
            Shortcut::CloseTab => (Verb::Close, tab),
            Shortcut::CloseSession => (Verb::Close, whole),
            _ => return self.goes_by_command(action),
        };
        if let Some((session, thing)) = server.session().zip(thing) {
            self.verb_on_server(session, thing, verb);
        }
        true
    }

    fn goes_by_command(&mut self, action: Shortcut) -> bool {
        match action {
            Shortcut::NewSession => self.make_session_on_server(""),
            Shortcut::NextTab => self.step_tab_of_server(1),
            Shortcut::PreviousTab => self.step_tab_of_server(-1),
            Shortcut::ScrollToBottom => self.end_of_server(),
            _ => return false,
        }
        true
    }

    fn step_tab_of_server(&mut self, step: isize) {
        let next = self.server().and_then(|server| server.tab_beside(step));
        if let Some(next) = next {
            self.go_beside_on_server(&next);
        }
    }

    /// To what the program shows now.
    fn end_of_server(&mut self) {
        let on = self.phone.server_mut();
        let Some(on) = on else { return };
        on.coast = None;
        if let Some(pane) = &mut on.server.pane
            && pane.come_back()
        {
            pane.draw();
        }
    }
}
