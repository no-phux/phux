//! A program with windows: `phux creator window` beside a server.
//!
//! The program is the browser that `CHROME` names, as anything else with a
//! window, and `sway` has to be on this computer. What it shows is the form that
//! the tests of pages have, and its title says what arrived there.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use phux_client_core::blocks::{OpenTab, Request};
use phux_core::SessionKey;
use phux_core::block::BlockKey;
use phux_protocol::input::key::{ModSet, PhysicalKey};
use phux_protocol::input::mouse::{MouseAction, MouseButton};
use phux_protocol::v2::client::ViewClose;
use phux_window::{Of, Options};
use serde_json::json;

use crate::cli::{Said, phux, with};
use crate::client::Client;
use crate::life::{made, session};
use crate::page::guest::{Host, is_refused};
use crate::page::{
    call, chrome, key, look, no_browser, picture, picture_of, pixels, pointer, read, reads, says,
    site, title,
};
use crate::server::{Server, built, until};

struct Here {
    server: Server,
    client: Client,
    session: SessionKey,
}

/// The arguments of a browser that shows `path` of a site, in a window without
/// anything around it.
fn shows(server: &Server, path: &str) -> Vec<String> {
    let mut argv = chrome();
    let profile = server.home.path().join("profile");
    argv.extend([
        "--no-first-run".to_owned(),
        // Nothing above the page that says it is being tested.
        "--test-type".to_owned(),
        // It says what is in a page only when told to.
        "--force-renderer-accessibility".to_owned(),
        "--disable-gpu".to_owned(),
        "--ozone-platform=wayland".to_owned(),
        format!("--user-data-dir={}", profile.display()),
        format!("--app={}{path}", site()),
    ]);
    argv
}

fn sh(script: &str) -> Vec<String> {
    ["/bin/sh", "-c", script].map(str::to_owned).to_vec()
}

/// What runs here because of this server's programs with windows.
fn left(server: &Server) -> Vec<String> {
    let said = Command::new("ps").args(["-axo", "pid=,args="]).output();
    let said = String::from_utf8_lossy(&said.unwrap().stdout).into_owned();
    let home = server.home.path().to_string_lossy().into_owned();
    let of_it = |line: &&str| line.contains(&home) && !line.contains("phux");
    said.lines().filter(of_it).map(str::to_owned).collect()
}

fn folders(server: &Server) -> Vec<PathBuf> {
    let all = std::fs::read_dir(server.dir().join("windows"));
    let all = all.into_iter().flatten().map(|one| one.unwrap().path());
    all.filter(|path| path.is_dir()).collect()
}

fn nothing_is_left(server: &Server) {
    until("nothing is left", || left(server).is_empty().then_some(()));
}

impl Here {
    fn new() -> Self {
        let server = Server::new();
        let mut client = Client::new(&server.socket());
        let session = session(&mut client, "work");
        Self {
            server,
            client,
            session,
        }
    }

    fn join(&mut self) {
        self.client = Client::new(&self.server.socket());
        self.client.watch(self.session);
    }

    fn open(&mut self, argv: Vec<String>) -> BlockKey {
        let options = Options {
            argv,
            ..Options::default()
        };
        let open = OpenTab::of(phux_window::app(&options).unwrap());
        let open = Request::open_tab(self.session, None, &open);
        made(&self.client.done(&open))
    }

    fn form(&mut self) -> BlockKey {
        let form = self.open(shows(&self.server, "one"));
        says(&mut self.client, form, "empty");
        form
    }

    /// Type `text` into it, once it is there: a window has its title before it
    /// listens.
    fn types(&mut self, form: BlockKey, text: &str) {
        until("what is typed", || {
            let client = &mut self.client;
            call(client, form, "click", &json!({"x": 300, "y": 100})).unwrap();
            call(client, form, "key", &json!({"key": "Control+a"})).unwrap();
            call(client, form, "type", &json!({"text": text})).unwrap();
            // A picture of it has what came before.
            read(client, form, "look");
            let title = title(client, form)?;
            title.starts_with(&format!("{text} at")).then_some(())
        });
    }

    /// How a person names it.
    fn at(&self, block: BlockKey) -> String {
        let view = self.client.mirror.view().unwrap();
        format!("@{}", view.block(block).unwrap().alias.0)
    }

    fn ends(&mut self, block: BlockKey) {
        self.client.until("it ended", |client| {
            client.mirror.view().unwrap().block(block).is_none()
        });
    }
}

/// Seen, typed into, clicked, scrolled and resized, and still there when the
/// server was killed and when a new program took its place.
#[test]
#[ignore = "needs sway and a browser, named by CHROME"]
fn a_program_with_windows_is_a_tile_like_any_other() {
    let mut here = Here::new();
    let form = here.form();
    here.types(form, "x");
    let client = &mut here.client;
    call(client, form, "key", &json!({"key": "Backspace"})).unwrap();
    says(client, form, "at 0");
    // At 200 the browser's own bar would be where the pointer goes.
    let view = look(client, form, "image/png", pixels(1200, 800, 150));
    picture_of(client, view, (1200, 800));

    pointer(client, view, MouseAction::Press, MouseButton::Left);
    pointer(client, view, MouseAction::Release, MouseButton::Left);
    key(client, view, PhysicalKey::H, ModSet::empty(), Some("h"));
    says(client, form, "h at 0");
    // Of keyboards that are not American.
    key(
        client,
        view,
        PhysicalKey::Digit2,
        ModSet::empty(),
        Some("é"),
    );
    key(client, view, PhysicalKey::Q, ModSet::empty(), Some("ж"));
    says(client, form, "héж at 0");
    key(client, view, PhysicalKey::Backspace, ModSet::empty(), None);
    says(client, form, "hé at 0");
    pointer(client, view, MouseAction::Press, MouseButton::Five);
    client.until("it scrolls", |client| {
        title(client, form).is_some_and(|title| title != "hé at 0")
    });
    client.send(ViewClose { stream: view });

    // Nobody looks, and it can be asked and driven.
    let was = title(client, form);
    call(client, form, "scroll", &json!({"dx": 40, "dy": 200})).unwrap();
    client.until("it scrolls further", |client| title(client, form) != was);
    call(client, form, "key", &json!({"key": "Control+a"})).unwrap();
    // It does not say what is marked with a key.
    call(client, form, "key", &json!({"key": "Control+c"})).unwrap();
    until("what is copied", || {
        let copied = reads(client, form, "copy").ok()?;
        let copied: serde_json::Value = serde_json::from_slice(&copied).ok()?;
        (copied["text"] == "hé").then_some(())
    });
    call(client, form, "paste", &json!({"text": "Grüße"})).unwrap();
    client.until("it is pasted", |client| {
        title(client, form).is_some_and(|title| title.starts_with("Grüße at"))
    });
    assert!(read(client, form, "look").starts_with(b"\x89PNG"));

    let was = title(&here.client, form).unwrap();
    here.server.crash();
    here.join();
    says(&mut here.client, form, &was);
    assert_eq!(phux(&here.server, &["upgrade", "--json"]).code, Some(0));
    here.join();
    call(&mut here.client, form, "type", &json!({"text": "!"})).unwrap();
    here.client.until("it goes on", |client| {
        title(client, form).is_some_and(|title| title.starts_with("Grüße! at"))
    });
    let view = look(&mut here.client, form, "image/png", pixels(600, 400, 100));
    picture_of(&mut here.client, view, (600, 400));
}

/// Without a change there is no other picture, however long somebody looks.
#[test]
#[ignore = "needs sway and a browser, named by CHROME"]
fn what_does_not_change_sends_nothing() {
    let mut here = Here::new();
    let empty = here.open(sh("sleep 60"));
    let client = &mut here.client;
    let view = look(client, empty, "image/png", pixels(300, 200, 100));
    picture(client, view);
    // Each is as much work as one of the film, and they come one by one.
    for _ in 0..30 {
        read(client, empty, "look");
    }
    assert!(!client.newest.iter().any(|newest| newest.stream == view));
}

#[test]
#[ignore = "needs sway"]
fn a_program_that_ends_says_how() {
    let mut here = Here::new();
    let broken = here.open(sh("exit 7"));
    here.client.until("it says its code", |client| {
        let left = client.mirror.view().unwrap().left();
        let of_it = left.iter().find(|left| left.block == broken);
        of_it.is_some_and(|left| format!("{:?}", left.why).contains("Exited { code: 7 }"))
    });
    nothing_is_left(&here.server);
    until("its files go", || {
        folders(&here.server).is_empty().then_some(())
    });

    let said = phux(
        &here.server,
        &["spawn", "--session", "work", "--app", "/no/such"],
    );
    assert!(said.err.contains("/no/such does not start"), "{said:?}");
}

/// Closed by a person, or by losing its screen or whoever has it.
#[test]
#[ignore = "needs sway and a browser, named by CHROME"]
fn nothing_of_a_program_outlasts_its_tile() {
    let mut here = Here::new();
    let form = here.form();
    assert!(!left(&here.server).is_empty());
    let closed = phux(&here.server, &["kill", "--yes", &here.at(form)]);
    assert_eq!(closed.code, Some(0), "{closed:?}");
    nothing_is_left(&here.server);
    until("its files go", || {
        folders(&here.server).is_empty().then_some(())
    });

    let form = here.form();
    let is_sway = |line: &&String| line.split_whitespace().nth(1) == Some("sway");
    let all = left(&here.server);
    stop(pid(all.iter().find(is_sway).unwrap()));
    here.ends(form);
    nothing_is_left(&here.server);

    here.form();
    stop(maker(&here.server).unwrap());
    nothing_is_left(&here.server);
}

/// The program that this server started to have them.
fn maker(server: &Server) -> Option<i32> {
    let said = Command::new("ps")
        .args(["-axo", "pid=,ppid=,args="])
        .output();
    let said = String::from_utf8_lossy(&said.unwrap().stdout).into_owned();
    let own = server.pid().to_string();
    let makes = |line: &&str| {
        line.split_whitespace().nth(1) == Some(&*own) && line.ends_with("creator window")
    };
    said.lines().find(makes).map(pid)
}

fn pid(line: &str) -> i32 {
    line.split_whitespace().next().unwrap().parse().unwrap()
}

fn stop(pid: i32) {
    kill(Pid::from_raw(pid), Signal::SIGKILL).unwrap();
}

struct Maker(Child);

impl Drop for Maker {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Everything by which a program finds the screen of whoever sits here.
const OWNERS: [&str; 9] = [
    "WAYLAND_DISPLAY",
    "DISPLAY",
    "XAUTHORITY",
    "DBUS_SESSION_BUS_ADDRESS",
    "AT_SPI_BUS_ADDRESS",
    "SWAYSOCK",
    "I3SOCK",
    "HYPRLAND_INSTANCE_SIGNATURE",
    "XDG_ACTIVATION_TOKEN",
];

fn maker_on_a_desk(home: &Path, socket: &Path, desk: &[(String, String)]) -> Maker {
    let mut command = Command::new(built("phux"));
    command
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin:/run/current-system/sw/bin")
        .env("PHUX_TERMINAL_ID", "of-the-owner")
        .envs(desk.iter().cloned())
        .arg("--socket")
        .arg(socket)
        .args(["creator", "window"])
        .stdin(Stdio::null());
    Maker(command.spawn().unwrap())
}

fn is_taken(server: &Server) -> Option<()> {
    let proof = server.dir().join("windows").join("proof");
    proof.exists().then_some(())
}

fn shown(server: &Server, name: &str) -> Said {
    let spawn = ["spawn", "--json", "--session", "work", "--window", name];
    phux(server, &spawn)
}

/// The screen that somebody sits at, seen and used from another place. Here a
/// screen of another server is that one.
#[test]
#[ignore = "needs sway and a browser, named by CHROME"]
fn the_screen_of_whoever_sits_here_is_a_tile_too() {
    let mut desk = Here::new();
    let form = desk.form();
    desk.types(form, "x");
    let way: serde_json::Value =
        serde_json::from_slice(&read(&mut desk.client, form, "env")).unwrap();
    let way = way["env"].as_object().unwrap().iter();
    let way: Vec<_> = way
        .map(|(name, value)| (name.clone(), value.as_str().unwrap().to_owned()))
        .collect();

    let mut here = Here::new();
    let home = here.server.home.path().to_owned();
    let _maker = maker_on_a_desk(&home, &here.server.socket(), &way);
    until("whoever makes them", || is_taken(&here.server));
    let at = format!("@{}", shown(&here.server, "screen").json()["terminal_id"]);
    phux(&here.server, &["agent", "page", "key", &at, "Control+a"]).ok();
    phux(&here.server, &["agent", "page", "type", &at, "from afar"]).ok();
    says(&mut desk.client, form, "from afar at 0");

    here.join();
    let screen = {
        let view = here.client.mirror.view().unwrap();
        let is_it = |block: &&phux_core::block::Block| {
            block.made_by.creator.as_str() == phux_window::CREATOR
        };
        view.blocks().find(is_it).unwrap().key
    };
    // It is as large as it is there, whatever this tile's size is.
    let view = look(&mut here.client, screen, "image/png", pixels(300, 200, 100));
    picture_of(&mut here.client, view, (1280, 800));

    let no = shown(&here.server, "screen:DP-9");
    assert!(no.err.contains("HEADLESS-1"), "{no:?}");
    assert_eq!(shown(&here.server, "Safari").code, Some(2));

    // Closing the tile leaves the screen as it is.
    phux(&here.server, &["kill", "--yes", &at]).ok();
    call(&mut desk.client, form, "type", &json!({"text": "!"})).unwrap();
    says(&mut desk.client, form, "from afar! at 0");
}

/// Not by Wayland or X11, nor by the bus, on which portals and the clipboard's
/// managers are too.
#[test]
#[ignore = "needs sway"]
fn a_program_finds_no_way_to_the_screen_of_whoever_sits_here() {
    let mut here = Here::new();
    let home = here.server.home.path().to_owned();
    let desk = OWNERS.map(|name| (name.to_owned(), "of-the-owner".to_owned()));
    let _maker = maker_on_a_desk(&home, &here.server.socket(), &desk);
    let said = home.join("said");
    until("whoever makes them", || {
        // The server gave it one when it took it.
        is_taken(&here.server)
    });
    let there = said.display();
    let script = format!(
        "{{ env; dbus-send --session --print-reply --dest=org.freedesktop.DBus / \
         org.freedesktop.DBus.ListNames; }} > {there}.new 2>&1; mv {there}.new {there}; sleep 60"
    );
    here.open(sh(&script));
    let said = until("what it finds", || std::fs::read_to_string(&said).ok());
    assert_eq!(maker(&here.server), None, "it was not made on that desk");
    assert!(!said.contains("of-the-owner"), "{said}");
    let own = here.server.dir().join("windows");
    let own = own.to_string_lossy();
    for name in ["WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "SWAYSOCK"] {
        let line = said
            .lines()
            .find(|line| line.starts_with(&format!("{name}=")));
        assert!(
            line.is_some_and(|line| line.contains(&*own)),
            "{name}: {line:?}"
        );
    }
    // Its bus answers, and nobody else is on it.
    assert!(said.contains("array ["), "{said}");
    assert!(!said.contains("org.freedesktop.portal"), "{said}");
}

/// The words of the command line, which knows nothing of windows.
#[test]
#[ignore = "needs sway and a browser, named by CHROME"]
fn the_command_line_opens_and_drives_one() {
    let here = Here::new();
    let shell = with(&here.server, "more", &["cat"]);
    let argv = shows(&here.server, "one");
    let mut open = vec![
        "spawn", "--json", "--target", &shell, "--app", &argv[0], "--",
    ];
    open.extend(argv[1..].iter().map(String::as_str));
    let form = format!("@{}", phux(&here.server, &open).json()["terminal_id"]);
    let title = |text: &str| {
        until(text, || {
            phux(&here.server, &["ls", "--json"])
                .out
                .contains(text)
                .then_some(())
        });
    };
    title("\"empty\"");
    // A window has its title before it listens.
    until("what is typed", || {
        phux(
            &here.server,
            &["agent", "page", "click", &form, "300", "100"],
        )
        .ok();
        phux(&here.server, &["agent", "page", "type", &form, "hello"]).ok();
        phux(&here.server, &["agent", "tree", "snapshot", &form]).ok();
        let all = phux(&here.server, &["ls", "--json"]).out;
        all.contains("hello at 0").then_some(())
    });
    let out = here.server.home.path().join("a.png");
    let out = out.to_str().unwrap();
    phux(
        &here.server,
        &["agent", "surface", "snapshot", &form, "--out", out],
    )
    .ok();
    assert!(std::fs::read(out).unwrap().starts_with(b"\x89PNG"));
}

/// What is in the windows has names, and is pressed by them.
#[test]
#[ignore = "needs sway and a browser, named by CHROME"]
fn what_is_in_a_window_is_read_and_pressed_by_name() {
    let mut here = Here::new();
    let page = here.open(shows(&here.server, "frames"));
    says(&mut here.client, page, "ran data,web");
    let at = here.at(page);
    let tree = until("the button", || {
        let tree = phux(&here.server, &["agent", "tree", "snapshot", &at]).out;
        tree.contains("\"new\"").then_some(tree)
    });
    assert!(tree.contains("frame"), "{tree}");
    // It opens another window, which this screen has too.
    phux(
        &here.server,
        &["agent", "tree", "click", &at, "--name", "new"],
    )
    .ok();
    until("the other window", || {
        let tree = read(&mut here.client, page, "tree");
        let tree = String::from_utf8_lossy(&tree);
        (tree.matches(r#""role":"frame""#).count() > 1).then_some(())
    });
}

/// What a terminal starts opens on the screen beside it, and goes with it.
#[test]
#[ignore = "needs sway and a browser, named by CHROME"]
fn a_terminal_can_have_a_screen() {
    let mut here = Here::new();
    let argv = shows(&here.server, "one");
    let mut open = vec!["spawn", "--json", "--session", "work", "--display", "--"];
    open.extend(argv.iter().map(String::as_str));
    let said = phux(&here.server, &open);
    let terminal = format!("@{}", said.json()["terminal_id"]);
    here.join();
    let screen = {
        let view = here.client.mirror.view().unwrap();
        let mut blocks = view.blocks();
        let is_screen = |block: &&phux_core::block::Block| {
            block.made_by.creator.as_str() == phux_window::CREATOR
        };
        blocks.find(is_screen).unwrap().key
    };
    says(&mut here.client, screen, "empty");
    phux(&here.server, &["kill", "--yes", &terminal]).ok();
    nothing_is_left(&here.server);

    let both = [
        "spawn",
        "--json",
        "--display",
        "--idempotency-key",
        "0123456789abcdef0123456789abcdef",
    ];
    let (why, _) = phux(&here.server, &both).refusal();
    assert_eq!(why, "unsupported_server");
}

/// What is on the screen of whoever sits there was not put into the session by
/// anybody, so a share of the session does not reach it. A program on a screen
/// of its own is like one in a terminal.
#[test]
fn a_share_of_the_session_is_not_one_of_the_screen() {
    let host = Host::new(&no_browser()).unwrap();
    let _maker = maker_on_a_desk(host.here.home.path(), &host.here.socket(), &[]);
    let screen = || phux_window::screen(&Of::default()).unwrap();
    let options = Options {
        argv: sh("exit"),
        ..Options::default()
    };

    let all = format!("*@session:{}", host.session);
    let mut guest = host.guest("session", &all);
    let app = phux_window::app(&options).unwrap();
    host.opens_as(&mut guest, app).unwrap();
    is_refused("open a screen", &host.opens_as(&mut guest, screen()));

    let mut named = host.guest("screen", "observe,create,input@display");
    host.opens_as(&mut named, screen()).unwrap();
}
