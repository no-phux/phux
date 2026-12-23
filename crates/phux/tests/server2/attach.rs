//! `phux2-attach`, the 2.0 terminal UI, on a pseudo-terminal: the real
//! program against the real server.

use std::io::{Read as _, Write as _};
use std::os::fd::BorrowedFd;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use libghostty_vt::Terminal;
use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::{PlaceAt, Side};
use phux_terminal::grid::SnapshotSynthesizer;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize};
use rustix::termios::LocalModes;

use crate::client::{Client, same};
use crate::life::{command, made, session, sh};
use crate::server::{Server, until};

/// A person's terminal with the program in it.
struct Desk {
    child: Box<dyn Child + Send + Sync>,
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn std::io::Write + Send>,
    /// Everything the program wrote.
    wrote: Arc<Mutex<Vec<u8>>>,
    /// How much of it was there at each size.
    sizes: Vec<(usize, PtySize)>,
}

const fn cells(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

impl Desk {
    fn new(server: &Server, session: &str) -> Self {
        Self::sized(server.home.path(), &server.dir(), session, cells(80, 24))
    }

    fn sized(home: &Path, dir: &Path, session: &str, size: PtySize) -> Self {
        let names = ["CARGO_BIN_EXE_phux2-attach", "NEXTEST_BIN_EXE_phux2-attach"];
        let binary = names.iter().find_map(std::env::var_os).unwrap();
        let mut command = CommandBuilder::new(binary);
        command.env_clear();
        command.env("HOME", home);
        command.env("TERM", "xterm-256color");
        command.cwd(home);
        command.args(["--dir".as_ref(), dir.as_os_str()]);
        command.args(["--session", session]);
        let pair = portable_pty::native_pty_system().openpty(size).unwrap();
        let child = pair.slave.spawn_command(command).unwrap();
        drop(pair.slave);
        let wrote = Arc::new(Mutex::new(Vec::new()));
        let mut reader = pair.master.try_clone_reader().unwrap();
        let sink = Arc::clone(&wrote);
        std::thread::spawn(move || {
            let mut some = [0; 8192];
            while let Ok(n @ 1..) = reader.read(&mut some) {
                sink.lock().unwrap().extend_from_slice(&some[..n]);
            }
        });
        Self {
            child,
            writer: pair.master.take_writer().unwrap(),
            master: pair.master,
            wrote,
            sizes: vec![(0, size)],
        }
    }

    /// What the person sees: all of it, as a terminal draws it.
    fn screen(&self) -> Vec<String> {
        let wrote = self.wrote.lock().unwrap().clone();
        let (_, first) = self.sizes[0];
        let mut terminal = Terminal::new(first.cols, first.rows).unwrap();
        let mut at = 0;
        for (from, size) in &self.sizes {
            terminal.vt_write(&wrote[at..*from]);
            terminal.resize(size.cols, size.rows, 8, 16).unwrap();
            at = *from;
        }
        terminal.vt_write(&wrote[at..]);
        let mut read = SnapshotSynthesizer::new().unwrap();
        read.screen_state(&terminal, 0).unwrap().lines
    }

    /// Wait until the screen is so.
    fn until(&self, what: &str, so: impl Fn(&[String]) -> bool) {
        let end = std::time::Instant::now() + crate::server::SOON;
        loop {
            let screen = self.screen();
            if so(&screen) {
                return;
            }
            assert!(
                std::time::Instant::now() < end,
                "never: {what}\n{}",
                screen.join("\n")
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn shows(&self, text: &str) {
        self.until(text, |screen| screen.iter().any(|line| line.contains(text)));
    }

    /// Type a line, and wait for the line that only its output has.
    fn runs(&mut self, line: &str, output: &str) {
        self.types(format!("{line}\r").as_bytes());
        self.until(output, |screen| {
            screen.iter().any(|on| on.trim_end() == output)
        });
    }

    fn types(&mut self, bytes: &[u8]) {
        self.writer.write_all(bytes).unwrap();
        self.writer.flush().unwrap();
    }

    fn resize(&mut self, cols: u16, rows: u16) {
        let size = cells(cols, rows);
        self.sizes.push((self.wrote.lock().unwrap().len(), size));
        self.master.resize(size).unwrap();
    }

    fn is_cooked(&self) -> bool {
        let raw = self.master.as_raw_fd().unwrap();
        // SAFETY: the master is ours and stays open for this borrow.
        #[allow(unsafe_code, reason = "the terminal modes of our own master")]
        let master = unsafe { BorrowedFd::borrow_raw(raw) };
        let modes = rustix::termios::tcgetattr(master).unwrap().local_modes;
        modes.contains(LocalModes::ECHO | LocalModes::ICANON)
    }

    /// Detach, and check that the terminal is as it was.
    fn detaches(&mut self) {
        self.types(b"\x01d");
        let status = until("it ends", || self.child.try_wait().unwrap());
        assert!(status.success(), "{status:?}");
        assert!(self.is_cooked());
        self.shows("it goes on");
        let wrote = self.wrote.lock().unwrap().clone();
        for undone in ["\x1b[?1049l", "\x1b[?1002l", "\x1b[?2004l", "\x1b[?25h"] {
            let on = undone.as_bytes();
            assert!(wrote.windows(on.len()).any(|some| some == on), "{undone:?}");
        }
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            drop(self.child.kill());
            drop(self.child.wait());
        }
    }
}

/// A session with one tab, whose shell is the same for everyone who runs this.
fn with_sh(server: &Server) -> Client {
    let mut client = Client::new(&server.socket());
    let key = session(&mut client, "work");
    client.done(&Request::open_tab(key, None, &OpenTab::of(sh())));
    client
}

/// Attach, draw, type, resize, detach, and find it all there again.
#[test]
fn a_person_uses_a_session_and_comes_back_to_it() {
    let server = Server::new();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    // Typed at once, before anything is drawn.
    desk.runs("echo $((40+2))", "42");
    desk.runs("stty size", "24 80");
    desk.resize(100, 30);
    desk.runs("clear; stty size", "30 100");
    desk.runs("kept=$((6*7000)); clear; echo a$kept", "a42000");
    desk.detaches();
    drop(desk);

    // The same shell, and what it showed, at another size.
    let mut desk = Desk::sized(server.home.path(), &server.dir(), "work", cells(60, 20));
    desk.shows("a42000");
    desk.runs("clear; echo b$kept; stty size", "b42000");
    desk.shows("20 60");
    desk.detaches();
}

/// Two panes: a line between them, and the keyboard goes where the person
/// looks or points.
#[test]
fn it_draws_every_pane_and_types_into_one() {
    let server = Server::new();
    let mut client = with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; echo $((1+1))left", "2left");
    client.until("the shell", |client| {
        client.mirror.view().unwrap().blocks().next().is_some()
    });
    let first = client.mirror.view().unwrap().blocks().next().unwrap().key;
    let right = command(&["/bin/sh", "-c", "stty -echo; printf ready; exec cat -v"]);
    let at = PlaceAt::Beside {
        block: first,
        side: Side::Right,
        share: None,
    };
    let block = made(&client.done(&Request::open(&right, at, None)));
    // Both are on one line, and the shell knows that it is narrower.
    desk.until("two panes", |screen| {
        screen[0].contains("2left") && screen[0].contains('│') && screen[0].contains("ready")
    });
    desk.runs_left("clear; stty size", "24 40");
    // A click there gives it the keyboard.
    desk.types(b"\x1b[<0;60;5M\x1b[<0;60;5mthere\r");
    desk.until("typed on the right", |screen| {
        screen.iter().any(|line| right_of(line).contains("there"))
    });
    // And the keys bring it back.
    desk.types(b"\x01\x1b[D");
    desk.runs_left("clear; echo $((2+2))back", "4back");
    client.done(&Request::kill(phux_core::block::CloseTarget::Block(block)));
    // Someone else closed it, so its shell has its room once this shows it.
    desk.until("one pane", |screen| {
        screen.iter().all(|line| !line.contains('│'))
    });
    desk.runs("clear; stty size", "24 80");
    desk.detaches();
}

fn right_of(line: &str) -> &str {
    line.split_once('│').map_or("", |(_, right)| right)
}

impl Desk {
    /// [`Self::runs`] in the left of two panes.
    fn runs_left(&mut self, line: &str, output: &str) {
        self.types(format!("{line}\r").as_bytes());
        self.until(output, |screen| {
            let mut left = screen.iter().map(|line| line.split('│').next());
            left.any(|left| left.is_some_and(|left| left.trim_end() == output))
        });
    }
}

/// The session is made when there is none, with the person's own shell.
#[test]
fn it_makes_a_session_that_is_not_there() {
    let server = Server::new();
    let mut desk = Desk::new(&server, "new");
    let mut client = Client::new(&server.socket());
    let made = until("a session", || {
        let sessions = client.host_view().sessions;
        let line = sessions.iter().find(|line| line.session.name == "new")?;
        Some(same(&line.session.key))
    });
    client.watch(made);
    let view = client.mirror.view().unwrap();
    let flavors: Vec<_> = view
        .blocks()
        .map(|on| on.made_by.flavor.to_string())
        .collect();
    assert_eq!(flavors, ["shell"]);
    desk.until("raw mode", |_| !desk.is_cooked());
    desk.detaches();
}

/// When its last program ends there is nothing to attach to.
#[test]
fn it_leaves_when_nothing_is_left() {
    let server = Server::new();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("echo $((40+2))", "42");
    desk.types(b"exit\r");
    let status = until("it ends", || desk.child.try_wait().unwrap());
    assert!(status.success(), "{status:?}");
    desk.shows("nothing is left in work");
    assert!(desk.is_cooked());
}

/// It says why, and leaves the terminal alone.
#[test]
fn it_says_that_there_is_no_server() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("two");
    let mut desk = Desk::sized(home.path(), &dir, "work", cells(80, 24));
    let status = until("it ends", || desk.child.try_wait().unwrap());
    assert!(!status.success());
    desk.shows("phux2-attach: ");
    assert!(desk.is_cooked());
}
