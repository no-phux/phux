//! A person at a pseudo-terminal with `phux2-attach` in it.

use std::io::{Read as _, Write as _};
use std::os::fd::BorrowedFd;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use libghostty_vt::Terminal;
use phux_client_core::blocks::{OpenTab, Request};
use phux_terminal::grid::SnapshotSynthesizer;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize};
use rustix::termios::LocalModes;

use crate::client::Client;
use crate::life::{session, sh};
use crate::server::{Server, until};

/// A person's terminal with the program in it.
pub struct Desk {
    pub child: Box<dyn Child + Send + Sync>,
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn std::io::Write + Send>,
    /// Everything the program wrote.
    wrote: Arc<Mutex<Vec<u8>>>,
    /// How much of it was there at each size.
    sizes: Vec<(usize, PtySize)>,
}

pub const fn cells(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

impl Desk {
    pub fn new(server: &Server, session: &str) -> Self {
        Self::sized(server.home.path(), &server.dir(), session, cells(80, 24))
    }

    pub fn sized(home: &Path, dir: &Path, session: &str, size: PtySize) -> Self {
        Self::patient(home, dir, session, size, 30)
    }

    /// One that waits so many seconds for a server that went away.
    pub fn patient(home: &Path, dir: &Path, session: &str, size: PtySize, wait: u32) -> Self {
        let names = ["CARGO_BIN_EXE_phux2-attach", "NEXTEST_BIN_EXE_phux2-attach"];
        let binary = names.iter().find_map(std::env::var_os).unwrap();
        let mut command = CommandBuilder::new(binary);
        command.env_clear();
        command.env("HOME", home);
        command.env("TERM", "xterm-256color");
        command.cwd(home);
        command.args(["--dir".as_ref(), dir.as_os_str()]);
        command.args(["--session", session, "--wait", &wait.to_string()]);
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
    pub fn screen(&self) -> Vec<String> {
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
    pub fn until(&self, what: &str, so: impl Fn(&[String]) -> bool) {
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

    pub fn shows(&self, text: &str) {
        self.until(text, |screen| screen.iter().any(|line| line.contains(text)));
    }

    /// Type a line, and wait for the line that only its output has.
    pub fn runs(&mut self, line: &str, output: &str) {
        self.types(format!("{line}\r").as_bytes());
        self.until(output, |screen| {
            screen.iter().any(|on| on.trim_end() == output)
        });
    }

    pub fn types(&mut self, bytes: &[u8]) {
        self.writer.write_all(bytes).unwrap();
        self.writer.flush().unwrap();
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        let size = cells(cols, rows);
        self.sizes.push((self.wrote.lock().unwrap().len(), size));
        self.master.resize(size).unwrap();
    }

    /// Something else writes over the person's terminal.
    pub fn garble(&self) {
        let mut wrote = self.wrote.lock().unwrap();
        wrote.extend_from_slice(b"\x1b[H\x1b[2Jgarbled");
    }

    /// The signal of a new size, though the size is what it was.
    pub fn signals_its_size(&self) {
        self.signals(rustix::process::Signal::WINCH);
    }

    /// Whether the program wrote exactly this to the terminal.
    pub fn was_written(&self, text: &str) -> bool {
        self.times_written(text) > 0
    }

    pub fn times_written(&self, text: &str) -> usize {
        let wrote = self.wrote.lock().unwrap().clone();
        let all = wrote.windows(text.len());
        all.filter(|some| *some == text.as_bytes()).count()
    }

    pub fn signals(&self, signal: rustix::process::Signal) {
        let pid = self.child.process_id().unwrap();
        let pid = rustix::process::Pid::from_raw(pid.try_into().unwrap()).unwrap();
        rustix::process::kill_process(pid, signal).unwrap();
    }

    pub fn is_cooked(&self) -> bool {
        let raw = self.master.as_raw_fd().unwrap();
        // SAFETY: the master is ours and stays open for this borrow.
        #[allow(unsafe_code, reason = "the terminal modes of our own master")]
        let master = unsafe { BorrowedFd::borrow_raw(raw) };
        let modes = rustix::termios::tcgetattr(master).unwrap().local_modes;
        modes.contains(LocalModes::ECHO | LocalModes::ICANON)
    }

    /// Detach, and check that the terminal is as it was.
    pub fn detaches(&mut self) {
        self.types(b"\x01d");
        self.is_over();
    }

    /// Check that it detached and left the terminal as it was.
    pub fn is_over(&mut self) {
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
pub fn with_sh(server: &Server) -> Client {
    let mut client = Client::new(&server.socket());
    let key = session(&mut client, "work");
    client.done(&Request::open_tab(key, None, &OpenTab::of(sh())));
    client
}
