//! The screen of a Mac as a film, on a Mac that lets this program see and use it.

use std::time::{Duration, Instant};

use phux_protocol::v2::client::ViewClose;
use serde_json::json;

use crate::cli::phux;
use crate::client::Client;
use crate::life::session;
use crate::page::{call, look, measure, picture, pixels, read};
use crate::server::Server;

/// It comes as JPEG and as PNG, a look is as large as they are, and what the
/// pointer does is seen at once.
#[test]
#[ignore = "needs a screen that is on, Screen Recording and Accessibility"]
fn a_screen_is_filmed_while_somebody_looks() {
    let server = Server::new();
    let work = session(&mut Client::new(&server.socket()), "work");
    let spawn = ["spawn", "--json", "--session", "work", "--window", "screen"];
    phux(&server, &spawn).json();
    let mut client = Client::new(&server.socket());
    client.watch(work);
    let screen = {
        let view = client.mirror.view().unwrap();
        let mut blocks = view.blocks();
        let is_it =
            |one: &&phux_core::block::Block| one.made_by.creator.as_str() == phux_window::CREATOR;
        blocks.find(is_it).unwrap().key
    };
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
