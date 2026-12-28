//! `phux web` from outside: how long its door stays open.

use std::error::Error;
use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::path::Path;

use portable_pty::{Child, CommandBuilder, MasterPty, PtySize};

use crate::server::{Server, built, until};

type Tested = Result<(), Box<dyn Error>>;

/// A shell on a terminal of its own, with a door in the background.
struct Terminal {
    shell: Box<dyn Child + Send + Sync>,
    /// `127.0.0.1:PORT`.
    host: String,
    master: Box<dyn MasterPty + Send>,
}

impl Terminal {
    fn new(server: &Server, page: &Path) -> Result<Self, Box<dyn Error>> {
        // Each job is a group of its own, so the end of the terminal is told to
        // the shell alone.
        let line = "set -m; \"$PHUX\" web --no-open & read -r _";
        let mut command = CommandBuilder::new("/bin/sh");
        command.args(["-c", line]);
        command.env_clear();
        command.env("PHUX", built("phux"));
        command.env("PATH", "/usr/bin:/bin:/run/current-system/sw/bin");
        command.env("HOME", server.home.path());
        command.env("TERM", "xterm-256color");
        command.env("PHUX_SOCKET", server.socket());
        command.env("PHUX_WEB_PAGE", page);
        command.cwd(server.home.path());
        let pair = portable_pty::native_pty_system().openpty(PtySize {
            rows: 24,
            cols: 200,
            ..PtySize::default()
        })?;
        let shell = pair.slave.spawn_command(command)?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader()?;
        let mut shown = Vec::new();
        let mut byte = [0];
        let host = loop {
            if reader.read(&mut byte)? == 0 {
                return Err(String::from_utf8_lossy(&shown).into());
            }
            shown.extend(byte);
            let text = String::from_utf8_lossy(&shown);
            let address = text.split_once("http://");
            if let Some((host, _)) = address.and_then(|(_, rest)| rest.split_once('/')) {
                break host.to_owned();
            }
        };
        TcpStream::connect(&host)?;
        Ok(Self {
            shell,
            host,
            master: pair.master,
        })
    }

    fn door_closes(&self, why: &str) {
        until(why, || {
            TcpStream::connect(&self.host).is_err().then_some(())
        });
    }
}

fn page() -> Result<tempfile::TempDir, Box<dyn Error>> {
    let page = tempfile::tempdir()?;
    for name in [
        "index.html",
        "phux.css",
        "phux.js",
        "phux.wasm.gz",
        "Icons.ttf.gz",
        "PaperMono-Regular.woff2",
    ] {
        std::fs::write(page.path().join(name), name)?;
    }
    Ok(page)
}

#[test]
fn a_door_in_the_background_ends_with_its_terminal() -> Tested {
    let (server, page) = (Server::new(), page()?);
    let mut terminal = Terminal::new(&server, page.path())?;
    let nobody = portable_pty::native_pty_system().openpty(PtySize::default())?;
    // Closed, as a window is.
    let master = std::mem::replace(&mut terminal.master, nobody.master);
    drop(master);
    terminal.door_closes("the door ends with the terminal");
    terminal.shell.wait()?;
    Ok(())
}

#[test]
fn a_door_in_the_background_ends_with_its_shell() -> Tested {
    let (server, page) = (Server::new(), page()?);
    let mut terminal = Terminal::new(&server, page.path())?;
    // The terminal stays, and somebody reads it: on a Mac the shell cannot end
    // before its last output is read.
    let mut shown = terminal.master.try_clone_reader()?;
    std::thread::spawn(move || std::io::copy(&mut shown, &mut std::io::sink()));
    writeln!(terminal.master.take_writer()?, "over")?;
    terminal.shell.wait()?;
    terminal.door_closes("the door ends with the shell");
    Ok(())
}
