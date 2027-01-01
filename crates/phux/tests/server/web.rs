//! `phux web` from outside: how long its door stays open.

use std::error::Error;
use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::path::Path;
use std::sync::mpsc::channel;

use phux_core::SessionKey;
use phux_core::block::BlockKey;
use phux_protocol::v2::{Hello, Open, Party, ToClient};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize};

use crate::browsers::opens;
use crate::cli::{phux, with};
use crate::client::{Client, same};
use crate::server::{SOON, Server, built, until};

type Tested = Result<(), Box<dyn Error>>;

/// What the shell says once there is no door.
const ENDED: &str = "the door has ended";

/// A shell on a terminal of its own, with a door in the background.
struct Terminal {
    shell: Box<dyn Child + Send + Sync>,
    /// `127.0.0.1:PORT`.
    host: String,
    master: Box<dyn MasterPty + Send>,
}

impl Terminal {
    fn new(server: &Server, page: &Path) -> Result<Self, Box<dyn Error>> {
        Self::with(server, page, "\"$PHUX\" web --no-open")
    }

    fn with(server: &Server, page: &Path, door: &str) -> Result<Self, Box<dyn Error>> {
        // Each job is a group of its own, so the end of the terminal is told to
        // the shell alone.
        let line = format!("set -m; {{ {door}; echo '{ENDED}'; }} & read -r _");
        let mut command = CommandBuilder::new("/bin/sh");
        command.args(["-c", &line]);
        command.env_clear();
        command.env("PHUX", built("phux"));
        command.env("EDGE", crate::runner::edge_bin());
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
        let (tells, told) = channel();
        // It reads no further than the address: the terminal is not closed while
        // it reads.
        std::thread::spawn(move || {
            let mut shown = String::new();
            let mut byte = [0];
            while matches!(reader.read(&mut byte), Ok(1)) {
                shown.push(char::from(byte[0]));
                let address = shown.split_once("http://");
                if let Some((host, _)) = address.and_then(|(_, rest)| rest.split_once('/')) {
                    drop(tells.send(Ok(host.to_owned())));
                    return;
                }
                if shown.contains(ENDED) {
                    drop(tells.send(Err(shown)));
                    return;
                }
            }
        });
        let host = told
            .recv_timeout(SOON)
            .map_err(|_| "no door was opened")??;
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

/// In a pane the page is that pane to the server, and not its owner: so phux
/// web has to be the one that connects, whatever program it becomes.
#[test]
fn a_page_that_a_pane_opened_speaks_as_that_pane() -> Tested {
    let (server, page) = (Server::new(), page()?);
    let line = format!(
        "stty cols 200; PHUX_WEB_PAGE='{}' '{}' web --no-open",
        page.path().display(),
        Path::new(&built("phux")).display(),
    );
    let at = with(&server, "work", &["/bin/sh", "-c", &line]);
    let address = until("the address", || {
        let said = phux(&server, &["snapshot", &at]).out;
        let shown: String = said.lines().map(str::trim_end).collect();
        let (_, rest) = shown.split_once("http://")?;
        let (host, token) = rest.split_once("/#token=")?;
        Some((host.to_owned(), token.get(..64)?.to_owned()))
    });
    let mut owner = Client::new(&server.socket());
    let sessions = owner.host_view().sessions;
    let work = sessions.iter().find(|one| one.session.name == "work");
    owner.watch(same::<SessionKey>(&work.ok_or("no work")?.session.key));
    let blocks = owner.session_view().blocks;
    let mut tab = opens(&address.0, &address.1)?;
    tab.send(Hello::new("a page"));
    let ToClient::HelloOk(hello) = tab.hear() else {
        return Err("no welcome".into());
    };
    let you = hello.you.ok_or("it is nobody")?;
    let Open::Known(Party::Block(you)) = &you.party else {
        return Err(format!("it is no block: {you:?}").into());
    };
    assert_eq!(
        same::<BlockKey>(&you.block),
        same::<BlockKey>(&blocks[0].block.key)
    );
    Ok(())
}

/// A GET of the door's first page.
fn first_page(host: &str) -> Result<String, Box<dyn Error>> {
    let mut door = TcpStream::connect(host)?;
    write!(
        door,
        "GET / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )?;
    let mut said = String::new();
    door.read_to_string(&mut said)?;
    Ok(said)
}

/// Built beside phux (`cargo build -p phux-pairing`). It takes the directory,
/// and the one file that phux carries.
#[test]
fn the_edge_opens_the_same_door() -> Tested {
    let (server, page) = (Server::new(), page()?);
    let (mut names, mut files) = (Vec::new(), Vec::new());
    for file in std::fs::read_dir(page.path())? {
        let name = file?.file_name().to_string_lossy().into_owned();
        writeln!(names, "{name} {}", name.len())?;
        files.extend(name.into_bytes());
    }
    let packed = server.home.path().join("phux.page");
    std::fs::write(&packed, [&names[..], b"\n", &files].concat())?;
    let door = "\"$EDGE\" web --socket \"$PHUX_SOCKET\" --page \"$PHUX_WEB_PAGE\" --no-open";
    for from in [page.path(), &packed] {
        let mut terminal = Terminal::with(&server, from, door)?;
        assert!(first_page(&terminal.host)?.ends_with("index.html"));
        writeln!(terminal.master.take_writer()?, "over")?;
        let mut shown = terminal.master.try_clone_reader()?;
        std::thread::spawn(move || std::io::copy(&mut shown, &mut std::io::sink()));
        terminal.shell.wait()?;
        terminal.door_closes("the door ends with the shell");
    }
    Ok(())
}
