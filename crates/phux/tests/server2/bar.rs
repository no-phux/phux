//! The bar of `phux2-attach`.

use phux_client_core::blocks::Request;

use crate::desk::{Desk, with_sh};
use crate::open::{has, server};

/// It names the tabs and shows which one is on screen, and a press on a name
/// goes there.
#[test]
fn the_bar_shows_the_tabs_and_takes_presses() {
    let server = server();
    let mut client = with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; echo $((1+1))first", "2first");
    desk.types(b"\x01,");
    desk.shows("Rename tab");
    desk.types(b"alpha\r");
    desk.until("its name", |screen| screen[0].contains("alpha"));
    desk.types(b"\x01cclear; echo $((2+1))second\r");
    desk.until("the second tab", |screen| has(screen, false, "3second"));
    // Someone else names it.
    client.until("two tabs", |client| {
        let view = client.mirror.view();
        view.is_some_and(|view| view.tabs().count() == 2)
    });
    let tab = client.mirror.view().unwrap().tabs().nth(1).unwrap().key;
    client.done(&Request::rename_tab(tab, Some("beta".to_owned())));
    desk.until("both names", |screen| {
        screen[0].contains("alpha") && screen[0].contains("beta")
    });
    let press = |desk: &mut Desk, name: &str| {
        let at = desk.screen()[0].find(name).unwrap();
        let before = desk.screen()[0][..at].chars().count() + 1;
        desk.types(format!("\x1b[<0;{before};1M\x1b[<0;{before};1m").as_bytes());
    };
    press(&mut desk, "alpha");
    desk.until("the first", |screen| has(screen, false, "2first"));
    // One that is on screen goes back to the one before.
    press(&mut desk, "alpha");
    desk.until("the second", |screen| has(screen, false, "3second"));
    // The key mode is said there, and nothing covers the pane for it.
    desk.types(b"\x01R");
    desk.until("the mode", |screen| {
        screen[0].to_lowercase().contains("resize") && screen[23].trim().is_empty()
    });
    desk.types(b"\r");
    desk.detaches();
}

/// Where the config says, or not at all.
#[test]
fn the_bar_is_where_the_config_has_it() {
    let server = server();
    with_sh(&server);
    let config = server.home.path().join(".config/phux");
    std::fs::create_dir_all(&config).unwrap();
    let file = config.join("config.toml");
    let bar = "[status]\nposition = 'bottom'\nleft = ['session-name']\n";
    std::fs::write(&file, bar).unwrap();
    let mut desk = Desk::new(&server, "work");
    desk.until("the bar below", |screen| screen[23].contains("work"));
    desk.runs("clear; stty size", "23 80");
    desk.until("the pane is above", |screen| {
        screen[0].trim_end() == "23 80"
    });
    desk.detaches();
    let none = "[status]\nleft = []\ncenter = []\nright = []\n";
    std::fs::write(&file, none).unwrap();
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; stty size", "24 80");
    desk.detaches();
}
