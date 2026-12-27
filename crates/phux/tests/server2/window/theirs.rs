//! The screen that somebody sits at: seen and used from elsewhere, and kept
//! from what has no business there.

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
