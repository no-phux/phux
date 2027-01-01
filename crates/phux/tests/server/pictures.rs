//! What a view starts from when the program shows Kitty pictures.

use std::error::Error;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

use base64::Engine as _;
use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::BlockKey;

use crate::client::Client;
use crate::life::{command, made, session};
use crate::server::Server;

type Tested = Result<(), Box<dyn Error>>;

/// The commands for a square picture that can't be made smaller.
fn picture(side: usize) -> Result<String, std::fmt::Error> {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let noise = std::iter::repeat_with(|| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed.to_le_bytes()[0]
    });
    let pixels: Vec<u8> = noise.take(side * side * 3).collect();
    let parts = pixels.chunks(3072);
    let last = parts.len() - 1;
    let mut out = String::new();
    for (at, part) in parts.enumerate() {
        let more = u8::from(at < last);
        let head = if at == 0 {
            format!("a=T,f=24,s={side},v={side},i=1,c=4,r=2,q=2,")
        } else {
            String::new()
        };
        let part = base64::engine::general_purpose::STANDARD.encode(part);
        write!(out, "\x1b_G{head}m={more};{part}\x1b\\")?;
    }
    Ok(out)
}

/// A block that shows it, says `drawn`, and goes on with `then`.
fn shows(server: &Server, side: usize, then: &str) -> Result<(Client, BlockKey), Box<dyn Error>> {
    let file = server.home.path().join("picture");
    std::fs::write(&file, picture(side)?)?;
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let script = format!(
        "stty -echo; cat '{}'; echo; echo drawn; {then}",
        file.display()
    );
    let opening = OpenTab::of(command(&["/bin/sh", "-c", &script]));
    let block = made(&client.done(&Request::open_tab(session, None, &opening)));
    let view = client.open_view(block, Some((80, 24)));
    client.shows(view, "drawn");
    Ok((client, block))
}

const PICTURE: &str = "\x1b_Ga=t,";

#[test]
fn who_comes_later_gets_the_pictures_too() -> Tested {
    let server = Server::new();
    let (_client, block) = shows(&server, 200, "exec cat")?;
    let mut later = Client::new(&server.socket());
    let view = later.open_view(block, None);
    later.shows(view, "drawn");
    assert!(later.views[&view].text().contains(PICTURE));
    Ok(())
}

/// More than a view may start from. The text is there, and the pictures are
/// not.
#[test]
fn pictures_that_do_not_fit_are_left_out() -> Tested {
    let server = Server::new();
    let (mut client, block) = shows(&server, 2000, "exec cat")?;
    let mut later = Client::new(&server.socket());
    let view = later.open_view(block, Some((100, 30)));
    later.shows(view, "drawn");
    assert!(!later.views[&view].text().contains(PICTURE));
    // Who types decides the size, and that gives everyone a new picture.
    let had = later.views[&view].cuts;
    later.type_in(view, "more\n");
    later.until("the new size", |later| later.views[&view].cuts > had);
    later.shows(view, "more");
    assert_eq!(later.views[&view].end, None);
    let own = client.open_view(block, None);
    client.shows(own, "more");
    Ok(())
}

/// A picture this large takes a while to read, and the program goes on
/// meanwhile. That alone puts nobody behind, on a slow link either.
#[test]
fn a_large_picture_does_not_come_again_and_again() -> Tested {
    let server = Server::new();
    let (_client, block) = shows(&server, 1300, "while :; do echo tick; sleep 0.01; done")?;
    std::thread::scope(|scope| {
        for per_second in [f64::INFINITY, 2_000_000.0] {
            let server = &server;
            scope.spawn(move || comes_once(server, block, per_second));
        }
    });
    Ok(())
}

/// A client that reads so much a second gets the picture once, and then what
/// the program prints.
fn comes_once(server: &Server, block: BlockKey, per_second: f64) {
    let mut later = Client::new(&server.socket());
    let view = later.open_view(block, None);
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(8) {
        later.hear();
        let read = f64::from(u32::try_from(later.read).unwrap());
        let due = Duration::from_secs_f64(read / per_second);
        std::thread::sleep(due.saturating_sub(began.elapsed()));
    }
    let ticks = String::from_utf8_lossy(&later.output)
        .matches("tick")
        .count();
    assert_eq!(later.views[&view].cuts, 1, "{per_second}: {ticks} ticks");
    assert!(ticks > 100, "{per_second}: {ticks} ticks");
}

/// Who types in one block sees it at once, though a large picture of another
/// is on its way to the same client.
#[test]
fn a_large_picture_holds_up_no_key_elsewhere() -> Tested {
    let server = Server::new();
    let (mut client, pictures) = shows(&server, 1300, "exec cat")?;
    let session = client.session.ok_or("no session")?;
    let opening = OpenTab::of(command(&["/bin/cat"]));
    let typed = made(&client.done(&Request::open_tab(session, None, &opening)));
    let mut other = Client::new(&server.socket());
    let echo = other.open_view(typed, None);
    // The large one is on its way before the other is so much as drawn.
    let shown = client.open_view(pictures, None);
    client.until("the picture", |client| client.views[&shown].cuts == 1);
    let typed = client.open_view(typed, Some((80, 24)));
    // So much went while the other was drawn.
    let before = client.views[&shown].bytes.len();
    client.type_in(typed, "hello\n");
    // It reads nothing until the answer is on its way, however long that takes.
    other.shows(echo, "hello");
    client.shows(typed, "hello");
    let had = client.views[&shown].bytes.len() - before;
    assert!(had < 2_000_000, "{had} bytes came before the key");
    client.until("the rest of the picture", |client| {
        client.views[&shown].bytes.len() > 4_000_000
    });
    Ok(())
}
