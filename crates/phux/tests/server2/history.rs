//! Reading back in what a block showed before.

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::{OnEnd, RunState};
use phux_protocol::v2::terminal::older_bytes;

use crate::client::Client;
use crate::desk::{Desk, with_sh};
use crate::life::{command, made, session, state};
use crate::server::Server;

const UP: &[u8] = b"\x1b[<64;5;5M";
const DOWN: &[u8] = b"\x1b[<65;5;5M";
/// On the first line below the bar while the person reads back.
const MARK: &str = " lines down";

fn first(screen: &[String]) -> Option<&str> {
    screen[1].split_whitespace().next()
}

fn is_now(screen: &[String]) -> bool {
    !screen.iter().any(|line| line.contains(MARK))
}

/// The keys and the wheel, and back again.
#[test]
fn a_person_reads_back_and_returns() {
    let server = Server::new();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; seq 1 200; echo $((40+2))end", "42end");
    desk.types(UP);
    desk.shows(" 3 lines down");
    desk.types(DOWN);
    desk.until("it is back", is_now);
    desk.types(b"\x01[g");
    desk.until("the first line", |screen| first(screen) == Some("1"));
    // It stays there when copying is over, until something is typed.
    desk.types(b"q");
    desk.until("no more copying", |screen| {
        first(screen) == Some("1") && !screen.iter().any(|line| line.contains("Copy mode"))
    });
    desk.runs("echo $((30+3))", "33");
    desk.until("it is back", is_now);
    desk.types(UP);
    desk.shows(" 3 lines down");
    // Whoever types sees it.
    desk.runs("echo $((50+5))", "55");
    desk.until("it is back", is_now);
    desk.detaches();
}

/// A picture has 5,000 lines. Older ones come when they are asked for.
#[test]
fn older_lines_come_when_they_are_wanted() {
    let server = Server::new();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; seq 1 12000; echo $((40+2))end", "42end");
    desk.detaches();
    drop(desk);

    let mut desk = Desk::new(&server, "work");
    desk.shows("42end");
    desk.types(b"\x01[g");
    desk.until("the first line", |screen| first(screen) == Some("1"));
    desk.types(b"q");
    desk.runs("echo $((50+5))", "55");
    desk.detaches();
}

/// Those of a program that ended too, which a view says at once: it ends with
/// its first picture.
#[test]
fn older_lines_outlive_their_program() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let mut opening = command(&["/bin/sh", "-c", "echo oldest; seq 1 12000; echo newest"]);
    opening.block.on_end = OnEnd::Keep;
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(opening))));
    client.until("it ended", |client| {
        state(client, block) == Some(RunState::Ended)
    });
    let usual = client.open_view(block, Some((80, 24)));
    client.shows(usual, "newest");
    assert!(!client.views[&usual].text().contains("oldest"));
    let whole = client.open_view_with(block, Some((80, 24)), Some(older_bytes(0)));
    client.shows(whole, "newest");
    client.shows(whole, "oldest");
}

/// What does not fit in a picture is said to be missing. Here every letter
/// has another colour than the last, which takes 20 bytes of a picture.
#[test]
fn it_says_when_older_lines_do_not_fit() {
    let server = Server::new();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    let script = r#"BEGIN{for(i=1;i<=11000;i++){s=i" ";for(j=0;j<70;j++)s=s"\033[38;2;"(j%2*100+100)";150;200mx";print s"\033[0m"}}"#;
    let file = server.home.path().join("long.awk");
    std::fs::write(&file, script).unwrap();
    let line = format!("clear; awk -f {}; echo $((40+2))end", file.display());
    desk.runs(&line, "42end");
    desk.detaches();
    drop(desk);

    let mut desk = Desk::new(&server, "work");
    desk.shows("42end");
    desk.types(b"\x01[g");
    desk.shows("older ones are not here");
    desk.until("the oldest that fits", |screen| {
        first(screen).is_some_and(|line| line.parse().is_ok_and(|line: u32| line > 1))
    });
    desk.types(b"q");
    desk.runs("echo $((50+5))", "55");
    desk.detaches();
}

/// What is read stays where it is while the program goes on.
#[test]
fn output_does_not_move_what_is_read() {
    let server = Server::new();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    let go = server.home.path().join("go");
    let wait = format!("until [ -e {} ]; do sleep 0.05; done", go.display());
    desk.types(format!("clear; seq 1 200; {wait}; seq 1001 1100\r").as_bytes());
    desk.until("the lines", |screen| {
        screen.iter().any(|line| line.trim_end() == "200")
    });
    desk.types(UP);
    desk.shows(" 3 lines down");
    let read = desk.screen();
    std::fs::write(go, "").unwrap();
    desk.shows(" 103 lines down");
    assert_eq!(first(&desk.screen()), first(&read));
    assert_eq!(desk.screen()[2..], read[2..]);
    desk.types(b"\r");
    desk.shows("1100");
    desk.detaches();
}

fn with(server: &Server, script: &str) -> Client {
    let mut client = Client::new(&server.socket());
    let key = session(&mut client, "work");
    let cat = command(&["/bin/sh", "-c", script]);
    client.done(&Request::open_tab(key, None, &OpenTab::of(cat)));
    client
}

/// A program that asks for the pointer gets the wheel.
#[test]
fn the_wheel_is_for_a_program_that_wants_it() {
    let server = Server::new();
    let script = "stty -echo -icanon; printf '\\033[?1000h\\033[?1006hready'; exec cat -v";
    with(&server, script);
    let mut desk = Desk::new(&server, "work");
    desk.shows("ready");
    desk.types(UP);
    // The bar is above it.
    desk.shows("^[[<64;5;4M");
    desk.detaches();
}

/// One that has the screen to itself gets arrow keys.
#[test]
fn the_wheel_is_arrow_keys_on_the_other_screen() {
    let server = Server::new();
    let script = "stty -echo -icanon; printf '\\033[?1049h\\033[?1007hready'; exec cat -v";
    with(&server, script);
    let mut desk = Desk::new(&server, "work");
    desk.shows("ready");
    desk.types(DOWN);
    desk.shows("ready^[[B^[[B^[[B");
    desk.detaches();
}
