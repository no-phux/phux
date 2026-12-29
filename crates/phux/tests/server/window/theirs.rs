//! The screen that somebody sits at: seen and used from elsewhere, and kept
//! from what has no business there.

use phux_protocol::input::InputEvent;
use phux_protocol::input::key::{KeyAction, KeyEvent};
use phux_window::Of;

use super::*;
use crate::page::guest::{Host, is_refused};
use crate::page::no_browser;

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
    let proof = server.beside("windows").join("proof");
    proof.exists().then_some(())
}

fn shown(server: &Server, name: &str) -> Said {
    let spawn = ["spawn", "--json", "--session", "work", "--window", name];
    phux(server, &spawn)
}

/// What a program needs to be on the screen of `form`.
fn way_to(desk: &mut Here, form: BlockKey) -> Vec<(String, String)> {
    let way = read(&mut desk.client, form, "env");
    let way: serde_json::Value = serde_json::from_slice(&way).unwrap();
    let way = way["env"].as_object().unwrap().iter();
    way.map(|(name, value)| (name.clone(), value.as_str().unwrap().to_owned()))
        .collect()
}

/// The screen that somebody sits at, seen and used from another place. Here a
/// screen of another server is that one.
#[test]
#[ignore = "needs sway and a browser, named by CHROME"]
fn the_screen_of_whoever_sits_here_is_a_tile_too() {
    let mut desk = Here::new();
    let form = desk.form();
    desk.types(form, "x");
    let way = way_to(&mut desk, form);

    let mut here = Here::new();
    let home = here.server.home.path().to_owned();
    let _maker = maker_on_a_desk(&home, &here.server.socket(), &way);
    until("whoever makes them", || is_taken(&here.server));
    let at = format!("@{}", shown(&here.server, "screen").json()["terminal_id"]);
    phux(&here.server, &["agent", "page", "key", &at, "Control+a"]).ok();
    phux(&here.server, &["agent", "page", "type", &at, "from afar"]).ok();
    says(&mut desk.client, form, "from afar at 0");

    here.join();
    let screen = here.made_here();
    // It is as large as it is there, whatever this tile's size is.
    let view = look(&mut here.client, screen, "image/png", pixels(300, 200, 100));
    picture_of(&mut here.client, view, (1280, 800));

    let no = shown(&here.server, "screen:DP-9");
    assert!(no.err.contains("HEADLESS-1"), "{no:?}");
    let no = shown(&here.server, "Safari");
    assert!(no.err.contains("only a Mac shows one window"), "{no:?}");
    assert_eq!(shown(&here.server, ":Docs").code, Some(2));

    // Closing the tile leaves the screen as it is.
    phux(&here.server, &["kill", "--yes", &at]).ok();
    call(&mut desk.client, form, "type", &json!({"text": "!"})).unwrap();
    says(&mut desk.client, form, "from afar! at 0");
}

/// A viewer that never says that something came up, or that goes away in the
/// middle, leaves nothing held on the screen of whoever sits there.
#[test]
#[ignore = "needs sway and a browser, named by CHROME"]
fn nothing_stays_held_on_the_screen_of_whoever_sits_there() {
    let mut desk = Here::new();
    let page = desk.server.home.path().join("held.html");
    let says_all = "<title>-</title><body style='height:100vh;margin:0'><script>\
        for (const [on, c] of [['keydown', 'd'], ['keyup', 'u'], ['mousedown', 'D'], ['mouseup', 'U']])\
        addEventListener(on, () => document.title = (document.title + c).slice(-4))</script>";
    std::fs::write(&page, says_all).unwrap();
    let mut argv = shows(desk.server.home.path(), "");
    argv.pop();
    argv.push(format!("--app=file://{}", page.display()));
    let form = desk.open(argv);
    says(&mut desk.client, form, "-");

    let mut here = Here::new();
    let way = way_to(&mut desk, form);
    let home = here.server.home.path().to_owned();
    let _maker = maker_on_a_desk(&home, &here.server.socket(), &way);
    until("whoever makes them", || is_taken(&here.server));
    shown(&here.server, "screen").json();
    here.join();
    let screen = here.made_here();
    let client = &mut here.client;
    let view = look(client, screen, "image/png", pixels(1280, 800, 100));
    picture(client, view);
    // The page hears nothing until it is really there.
    until("it hears", || {
        pointer(client, view, MouseAction::Press, MouseButton::Left);
        pointer(client, view, MouseAction::Release, MouseButton::Left);
        read(&mut desk.client, form, "look");
        title(&desk.client, form)?.ends_with('U').then_some(())
    });
    let pressed = KeyEvent {
        action: KeyAction::Press,
        key: PhysicalKey::A,
        mods: ModSet::empty(),
        consumed_mods: ModSet::empty(),
        composing: false,
        text: Some("a".to_owned()),
        unshifted_codepoint: None,
    };
    client.event_in(view, &InputEvent::Key(pressed));
    // Clicks that it heard late came before this.
    says(&mut desk.client, form, "DUdu");
    pointer(client, view, MouseAction::Press, MouseButton::Left);
    says(&mut desk.client, form, "UduD");
    client.send(ViewClose { stream: view });
    says(&mut desk.client, form, "duDU");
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
    let by_sway = home.join("by-sway");
    let also = home.join("also.sh");
    std::fs::write(
        &also,
        format!("env > {0}.new; mv {0}.new {0}", by_sway.display()),
    )
    .unwrap();
    let script = format!(
        "swaymsg exec 'sh {}'; {{ env; dbus-send --session --print-reply --dest=org.freedesktop.DBus / \
         org.freedesktop.DBus.ListNames; }} > {there}.new 2>&1; mv {there}.new {there}; sleep 60",
        also.display()
    );
    here.open(sh(&script));
    let said = until("what it finds", || std::fs::read_to_string(&said).ok());
    assert_eq!(maker(&here.server), None, "it was not made on that desk");
    assert!(!said.contains("of-the-owner"), "{said}");
    // Nor does what is started by way of sway.
    let also = until("what sway starts", || {
        std::fs::read_to_string(&by_sway).ok()
    });
    assert!(!also.contains("of-the-owner"), "{also}");
    let bus = |said: &str| {
        let mut lines = said.lines();
        let bus = lines.find(|line| line.starts_with("DBUS_SESSION_BUS_ADDRESS="));
        bus.map(str::to_owned)
    };
    assert_eq!(bus(&also), bus(&said));
    let own = here.server.beside("windows");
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

/// A share to watch has the picture, and not what a person pasted there, what is
/// scrolled away, or the way to that screen.
#[test]
#[ignore = "needs sway and a browser, named by CHROME"]
fn whoever_only_watches_gets_the_picture_and_nothing_more() {
    let host = Host::new(&no_browser()).unwrap();
    let home = host.here.home.path();
    // The way to its own socket leaves no room for those of a screen.
    let socket = home.join("s.sock");
    std::os::unix::fs::symlink(host.here.socket(), &socket).unwrap();
    let _maker = maker_on_a_desk(home, &socket, &[]);
    let proof = home.join("s.windows/proof");
    until("whoever makes them", || proof.exists().then_some(()));
    let mut hands = host.guest("hands", &format!("input@session:{}", host.session));
    let mut watcher = host.guest("watcher", &format!("observe@session:{}", host.session));
    let options = Options {
        argv: shows(home, "one"),
        ..Options::default()
    };
    let form = phux_window::app(&options).unwrap();
    let form = host.opens_as(&mut hands, form).unwrap();
    says(&mut hands, form, "empty");
    says(&mut watcher, form, "empty");

    let scope = format!("inventory,observe,input@session:{}", host.session);
    let mut typist = host.device("typist", &[&scope]);
    says(&mut typist, form, "empty");
    let bind = call(
        &mut typist,
        form,
        phux_window::ENDS_WITH,
        &json!({"block": form}),
    );
    is_refused("change what the screen ends with", &bind);

    for method in ["copy", "tree", "env"] {
        is_refused(method, &reads(&mut watcher, form, method));
    }
    assert!(reads(&mut watcher, form, "look").is_ok());
    for method in ["tree", "env"] {
        assert!(reads(&mut hands, form, method).is_ok(), "{method}");
    }
}
