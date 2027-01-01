//! The screen of a Mac and the windows on it as a film, on a Mac that lets this
//! program see and use them.

use std::process::Command;
use std::time::{Duration, Instant};

use phux_core::block::BlockKey;
use phux_protocol::ids::StreamId;
use phux_protocol::v2::client::ViewClose;
use serde_json::json;

use crate::cli::phux;
use crate::client::Client;
use crate::life::session;
use crate::page::{call, look, measure, note, picture, pixels, read};
use crate::server::{Server, until};

/// Have one made, as `how` says, and somebody who sees the session.
fn shows(server: &Server, how: &[&str]) -> (Client, BlockKey) {
    let work = session(&mut Client::new(&server.socket()), "work");
    let spawn = ["spawn", "--json", "--session", "work"];
    phux(server, &[&spawn, how].concat()).json();
    let mut client = Client::new(&server.socket());
    client.watch(work);
    let key = made(&client).unwrap();
    (client, key)
}

fn made(client: &Client) -> Option<BlockKey> {
    let view = client.mirror.view().unwrap();
    let mut blocks = view.blocks();
    let is_it =
        |one: &&phux_core::block::Block| one.made_by.creator.as_str() == phux_window::CREATOR;
    blocks.find(is_it).map(|one| one.key)
}

/// It comes as JPEG and as PNG, a look is as large as they are, and what the
/// pointer does is seen at once.
#[test]
#[ignore = "needs a screen that is on, Screen Recording and Accessibility"]
fn a_screen_is_filmed_while_somebody_looks() {
    let server = Server::new();
    let (mut client, screen) = shows(&server, &["--window", "screen"]);
    // Nobody looks yet, and it is there all the same.
    let alone = read(&mut client, screen, "look");
    assert!(alone.starts_with(b"\x89PNG"));
    let size = measure(&alone).unwrap();

    let film = look(&mut client, screen, "image/jpeg", pixels(300, 200, 100));
    let first = picture(&mut client, film);
    assert!(first.starts_with(b"\xff\xd8"), "it is a JPEG");
    assert_eq!(measure(&first), Some(size));
    let sharp = look(&mut client, screen, "image/png", pixels(300, 200, 100));
    let same = picture(&mut client, sharp);
    assert!(same.starts_with(b"\x89PNG"));
    assert_eq!(measure(&same), Some(size));
    client.send(ViewClose { stream: sharp });
    assert_eq!(measure(&read(&mut client, screen, "look")), Some(size));

    // Nothing but the pointer has to move there.
    let began = Instant::now();
    let mut count = 0;
    while began.elapsed() < Duration::from_secs(3) {
        let far = 50 + count % 200;
        let drag = json!({"x1": 5, "y1": 400, "x2": 5 + far, "y2": 400});
        call(&mut client, screen, "drag", &drag).unwrap();
        picture(&mut client, film);
        count += 1;
    }
    assert!(count > 10, "{count} pictures in {:?}", began.elapsed());
}

fn asks(script: &str) -> String {
    let said = Command::new("osascript").args(["-e", script]).output();
    String::from_utf8(said.unwrap().stdout).unwrap()
}

/// What the document of that name says in the editor of the person.
fn text(name: &str) -> String {
    asks(&format!(
        "tell application \"TextEdit\" to get text of document \"{name}\""
    ))
}

fn closes(name: &str) {
    asks(&format!(
        "tell application \"TextEdit\" to close document \"{name}\" saving no"
    ));
}

/// Of two windows of one program the one behind is shown, read and typed into, and
/// the other one is left alone. The tile ends with the window, not with the program.
#[test]
#[ignore = "needs a screen that is on, Screen Recording, Accessibility and to steer TextEdit"]
fn a_window_that_is_open_is_shown_alone() {
    let server = Server::new();
    let notes = tempfile::tempdir().unwrap();
    // The editor may open again what another run left.
    let [behind, before] =
        ["behind", "before"].map(|is| format!("{is}-{}.txt", std::process::id()));
    for name in [&behind, &before] {
        let file = notes.path().join(name);
        std::fs::write(&file, format!("this is {name}\n")).unwrap();
        let mut open = Command::new("open");
        let opened = open.args(["-a", "TextEdit"]).arg(file).status();
        assert!(opened.unwrap().success());
        until("the editor", || {
            text(name).contains(name.as_str()).then_some(())
        });
    }
    let which = format!("textedit:{}", behind.to_uppercase());
    let (mut client, window) = shows(&server, &["--window", &which]);

    let film = look(&mut client, window, "image/jpeg", pixels(300, 200, 100));
    // It grows a little while it opens.
    let size = until("a film as large as a look", || {
        let size = measure(&picture(&mut client, film));
        (measure(&read(&mut client, window, "look")) == size).then_some(size?)
    });

    let tree = String::from_utf8(read(&mut client, window, "tree")).unwrap();
    assert!(tree.contains(&format!("this is {behind}")), "{tree}");
    assert!(!tree.contains(&before), "{tree}");

    call(&mut client, window, "type", &json!({"text": "4711 "})).unwrap();
    until("what was typed", || {
        text(&behind).contains("4711").then_some(())
    });
    assert!(!text(&before).contains("4711"));

    // The film goes on in the new size.
    asks(&format!(
        "tell application \"TextEdit\" to set bounds of window \"{behind}\" to {{50, 80, 450, 380}}"
    ));
    until("the new size", || {
        let now = measure(&picture(&mut client, film)).unwrap();
        (now.0 * 3 == now.1 * 4 && now != size).then_some(())
    });

    closes(&behind);
    client.until("its end", |client| made(client).is_none());
    assert!(text(&before).contains(&before));
    closes(&before);
}

/// A program that is started for its tile is filmed too, and quits with it.
#[test]
#[ignore = "needs a screen that is on, Screen Recording and Accessibility"]
fn a_program_is_filmed_too() {
    let server = Server::new();
    let (mut client, program) = shows(&server, &["--app", "Calculator"]);
    let film = look(&mut client, program, "image/jpeg", pixels(300, 200, 100));
    let first = picture(&mut client, film);
    assert!(first.starts_with(b"\xff\xd8"), "it is a JPEG");
    let is_open = || !asks("application \"Calculator\" is running").contains("false");
    assert!(is_open());
    let at = client
        .mirror
        .view()
        .unwrap()
        .block(program)
        .unwrap()
        .alias
        .0;
    phux(&server, &["kill", "--yes", &format!("@{at}")]).ok();
    until("its end", || (!is_open()).then_some(()));
}

/// Nothing comes of a window behind a lock, and the tile says why.
#[test]
#[ignore = "needs a Mac that is locked with a window of Safari open, and Screen Recording"]
fn a_mac_that_is_locked_says_so() {
    let server = Server::new();
    let (mut client, window) = shows(&server, &["--window", "Safari"]);
    look(&mut client, window, "image/jpeg", pixels(300, 200, 100));
    client.until("why there is no picture", |client| {
        note(client, window).is_some_and(|why| why.contains("lock"))
    });
}

/// Take every picture, as an app does, until its note is as `so` has it.
#[track_caller]
fn noted(client: &mut Client, block: BlockKey, film: StreamId, so: impl Fn(Option<&str>) -> bool) {
    let ends = Instant::now() + Duration::from_secs(20);
    loop {
        let now = note(client, block);
        if so(now.as_deref()) {
            return;
        }
        assert!(Instant::now() < ends, "its note stays {now:?}");
        if client.newest.iter().any(|newest| newest.stream == film) {
            picture(client, film);
        } else {
            client.hear();
        }
    }
}

/// It falls asleep while somebody looks, says so, and goes on once it is awake.
fn sleeps_and_wakes(how: &[&str]) {
    let server = Server::new();
    let (mut client, shown) = shows(&server, how);
    let film = look(&mut client, shown, "image/jpeg", pixels(300, 200, 100));
    picture(&mut client, film);
    noted(&mut client, shown, film, |note| note.is_none());
    let sleeps = Command::new("pmset").arg("displaysleepnow").status();
    assert!(sleeps.unwrap().success());
    noted(&mut client, shown, film, |note| {
        note.is_some_and(|why| why.contains("asleep"))
    });
    let wakes = Command::new("caffeinate").args(["-u", "-t", "5"]).status();
    assert!(wakes.unwrap().success());
    noted(&mut client, shown, film, |note| note.is_none());
}

#[test]
#[ignore = "needs a screen that is on and asks for no password, and Screen Recording"]
fn a_screen_that_falls_asleep_says_so_and_comes_back() {
    sleeps_and_wakes(&["--window", "screen"]);
}

#[test]
#[ignore = "needs a screen that is on and asks for no password, and Screen Recording"]
fn a_window_whose_screen_falls_asleep_says_so_and_comes_back() {
    sleeps_and_wakes(&["--app", "Calculator"]);
}
