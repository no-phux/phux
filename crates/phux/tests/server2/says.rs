//! What a program tells the terminal: the bell, notifications, the clipboard.

use std::error::Error;
use std::time::Duration;

use phux_client_core::blocks::{Happened, OpenTab, Opening, Request};
use phux_core::block::{BlockKey, OnEnd, PlaceAt, RunState, Side};
use phux_protocol::v2::client::Showing;
use phux_protocol::v2::terminal::{BELL, NOTIFY, NOTIFY_BODY, Notify};
use rustix::process::Signal;

use crate::client::{Client, same};
use crate::desk::Desk;
use crate::life::{command, made, session, state};
use crate::person::configure;
use crate::server::{Server, until};

type Tested = Result<(), Box<dyn Error>>;

/// A server for a person with this config.
fn configured(text: &str) -> Result<Server, Box<dyn Error>> {
    let home = tempfile::tempdir()?;
    configure(home.path(), text)?;
    Ok(Server::at(home))
}

/// `sh` that shows nothing that is typed.
fn quiet(script: &str) -> Opening {
    command(&["/bin/sh", "-c", &format!("stty -echo; {script}")])
}

fn unseen(client: &Client, block: BlockKey) -> Option<Happened> {
    let live = client.mirror.view()?.live_of(block)?;
    live.unseen.as_ref()?.what.known().copied()
}

fn notified(client: &Client) -> Vec<Notify> {
    let said = client.said.iter();
    let said = said.filter(|(_, name, body)| name == NOTIFY && body.format.as_str() == NOTIFY_BODY);
    said.filter_map(|(.., body)| serde_json::from_slice(&body.bytes).ok())
        .collect()
}

fn note(title: &str, body: Option<&str>) -> Notify {
    Notify {
        title: title.to_owned(),
        body: body.map(str::to_owned),
        level: None,
    }
}

/// A bell stays until someone looks. A notification is heard once.
#[test]
fn a_bell_is_unseen_and_a_notification_is_told() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let rings = quiet("printf '\\007'; exec cat");
    let rings = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(rings))));
    client.until("a bell", |client| {
        unseen(client, rings) == Some(Happened::Bell)
    });
    client.until("its event", |client| {
        let said = client.said.iter();
        said.map(|(block, name, _)| (*block, name.as_str()))
            .eq([(rings, BELL)])
    });

    // The last words of a program count too, and of many the newest does.
    let many = "printf '\\033]9;one\\007\\033]9;two\\007\\033]777;notify;built;all of it\\007'";
    let mut ends = quiet(many);
    ends.block.on_end = OnEnd::Keep;
    let ends = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(ends))));
    client.until("the newest", |client| {
        notified(client)
            .last()
            .is_some_and(|note| note.title == "built")
    });
    assert_eq!(
        notified(&client).last(),
        Some(&note("built", Some("all of it")))
    );
    assert!(notified(&client).len() < 3);
    client.until("its bell", |client| {
        unseen(client, ends) == Some(Happened::Bell)
    });

    // Who comes later hears of the bell, and not of the notification.
    let mut later = Client::new(&server.socket());
    later.watch(session);
    assert_eq!(unseen(&later, ends), Some(Happened::Bell));
    assert_eq!(later.said, []);

    // A person who looks has seen it.
    let desk = Desk::new(&server, "work");
    later.until("someone looks", |client| {
        let left = [rings, ends].map(|block| unseen(client, block));
        left.contains(&None)
    });
    drop(desk);
}

/// What a program prints while nobody looks is new until somebody does.
#[test]
fn output_is_unseen_until_someone_looks() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let echoes = quiet("echo first; read x; echo $x; exec cat");
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(echoes))));
    let is_new = |client: &Client| unseen(client, block) == Some(Happened::Output);
    client.until("its first words", is_new);
    let looks = |visible: Vec<_>| Showing {
        session: Some(same(&session)),
        tab: None,
        block: None,
        zoomed: None,
        visible: Some(visible),
    };
    client.send(looks(vec![same(&block)]));
    client.until("they are seen", |client| unseen(client, block).is_none());

    client.send(looks(Vec::new()));
    let view = client.open_view(block, Some((80, 24)));
    client.type_in(view, "second\n");
    client.until("the next ones", is_new);
}

#[test]
fn a_person_can_have_no_notifications_from_programs() -> Tested {
    let server = configured("[notifications]\nfrom-programs = \"off\"\n")?;
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let mut asks = quiet("printf '\\033]9;one\\007'");
    asks.block.on_end = OnEnd::Keep;
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(asks))));
    client.until("it ended", |client| {
        state(client, block) == Some(RunState::Ended)
    });
    assert_eq!(unseen(&client, block), Some(Happened::Bell));
    assert_eq!(notified(&client), []);
    Ok(())
}

const COPIES: &str = "printf '\\033]52;c;Y29waWVk\\007'";
const COPIED: &str = "\x1b]52;c;Y29waWVk\x07";
const NOTIFIES: &str = "printf '\\033]9;built\\007'";
const NOTIFIED: &str = "\x1b]9;built";

/// So that a block on screen notifies as well.
const EAGER: &str = "[notifications]\nsuppress-focused = false\n";

/// One tab with this in it, and a person who sees it.
fn desk_with(server: &Server, opening: Opening) -> (Client, BlockKey, Desk) {
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(opening))));
    let desk = Desk::new(server, "work");
    desk.shows("ready");
    (client, block, desk)
}

/// `ready`, and once Enter was typed a copy, a notification and `done`.
fn copies_and_notifies() -> Opening {
    quiet(&format!(
        "printf ready; read go; {COPIES}; {NOTIFIES}; printf done; exec cat"
    ))
}

/// Type Enter, and wait until both came once.
fn has_both(desk: &mut Desk) {
    desk.types(b"\r");
    desk.shows("done");
    until("both", || {
        (desk.was_written(COPIED) && desk.was_written(NOTIFIED)).then_some(())
    });
}

#[test]
fn the_picture_at_attach_copies_and_notifies_nothing() -> Tested {
    let server = configured(EAGER)?;
    let (_client, _, mut desk) = desk_with(&server, copies_and_notifies());
    has_both(&mut desk);

    let later = Desk::new(&server, "work");
    later.shows("done");
    std::thread::sleep(Duration::from_millis(200));
    assert!(!later.was_written(COPIED) && !later.was_written(NOTIFIED));
    Ok(())
}

#[test]
fn the_picture_after_a_reconnect_copies_and_notifies_nothing() -> Tested {
    let mut server = configured(EAGER)?;
    let (_client, _, mut desk) = desk_with(&server, copies_and_notifies());
    has_both(&mut desk);

    server.restart();
    desk.shows("Press Enter to start it again.");
    desk.types(b"\r");
    desk.until("it starts again", |screen| {
        let has = |text: &str| screen.iter().any(|line| line.contains(text));
        has("ready") && !has("done")
    });
    assert_eq!(desk.times_written(COPIED), 1);
    assert_eq!(desk.times_written(NOTIFIED), 1);
    Ok(())
}

/// One that fell behind gets a picture in place of what it missed. The
/// notification is an event and comes once, however far behind it is.
#[test]
fn a_picture_in_place_of_what_was_missed_copies_nothing() -> Tested {
    let server = configured(EAGER)?;
    let much = "yes 0123456789012345678901234567890123456789 | head -c 9000000";
    let script = format!(
        "printf ready; read go; {much}; {COPIES}; {NOTIFIES}; {much}; echo; echo all-of-it.; exec cat"
    );
    let (mut client, block, desk) = desk_with(&server, quiet(&script));
    desk.signals(Signal::STOP);
    // Typed by someone else, for the desk stands still.
    let typing = client.open_view(block, Some((80, 24)));
    client.type_in(typing, "\n");
    client.shows(typing, "all-of-it.");
    desk.signals(Signal::CONT);
    desk.shows("all-of-it.");
    until("the event", || desk.was_written(NOTIFIED).then_some(()));
    std::thread::sleep(Duration::from_millis(200));
    assert!(!desk.was_written(COPIED));
    assert_eq!(desk.times_written(NOTIFIED), 1);
    Ok(())
}

/// A resize gives everyone a new picture, which may stand for a copy that
/// nobody was sent yet. It is heard all the same, and once.
#[test]
fn every_copy_is_heard_once_while_the_size_changes() {
    const COPIES: usize = 100_000;
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let script = format!(
        "printf ready; read go; i=0; while [ $i -lt {COPIES} ]; do i=$((i+1)); \
         printf '\\033]52;c;%s\\007' $i; done; printf all-of-it; exec cat"
    );
    let block = OpenTab::of(quiet(&script));
    let block = made(&client.done(&Request::open_tab(session, None, &block)));
    let view = client.open_view(block, Some((80, 24)));
    client.shows(view, "ready");
    client.type_in(view, "\n");
    let first = client.views[&view].cuts;
    let mut asked = first;
    while !client.output.ends_with(b"all-of-it") {
        let cuts = client.views[&view].cuts;
        if cuts >= asked {
            asked = cuts + 1;
            client.resize(view, 80 + cuts % 2, 24);
        }
        client.hear();
    }
    assert!(
        client.views[&view].cuts > first + 3,
        "too few pictures came meanwhile"
    );
    let output = String::from_utf8_lossy(&client.output);
    let heard = output.split("\x1b]52;c;").skip(1);
    let heard: Vec<&str> = heard.filter_map(|copy| copy.split('\x07').next()).collect();
    let all: Vec<String> = (1..=COPIES).map(|copy| copy.to_string()).collect();
    let lost = all
        .iter()
        .zip(&heard)
        .position(|(copy, heard)| copy != heard);
    assert_eq!((heard.len(), lost), (COPIES, None));
}

/// Two people on one session: each has their own clipboard, and it follows
/// their own keyboard. With both in one pane, both get what it copies.
#[test]
fn a_copy_is_for_who_has_the_keyboard_there() {
    let server = Server::new();
    let copies = |text: &str, name: &str| {
        let copy = format!("read go; printf '\\033]52;c;{text}\\007");
        quiet(&format!(
            "printf ready; {copy}{name}-one'; {copy}{name}-two'; exec cat"
        ))
    };
    let (mut client, block, mut left) = desk_with(&server, copies("bGVmdA==", "left"));
    let at = PlaceAt::Beside {
        block,
        side: Side::Right,
        share: None,
    };
    client.done(&Request::open(&copies("cmlnaHQ=", "right"), at, None));
    let mut right = Desk::new(&server, "work");
    for desk in [&left, &right] {
        desk.until("both", |screen| {
            screen.concat().matches("ready").count() == 2
        });
    }
    let [of_left, of_right] = ["bGVmdA==", "cmlnaHQ="].map(|text| format!("\x1b]52;c;{text}\x07"));
    let copies = |desk: &Desk| [&of_left, &of_right].map(|text| desk.times_written(text));

    // Where someone's keyboard is shows only in what they type, so the one on
    // the right goes first.
    right.types(b"\x01l\r");
    for desk in [&left, &right] {
        desk.shows("right-one");
    }
    left.types(b"\x01h\r");
    for desk in [&left, &right] {
        desk.shows("left-one");
    }
    until("a copy each", || {
        (copies(&left)[0] == 1 && copies(&right)[1] == 1).then_some(())
    });
    assert_eq!((copies(&left), copies(&right)), ([1, 0], [0, 1]));

    right.types(b"\x01h\r");
    for desk in [&left, &right] {
        desk.shows("left-two");
    }
    until("both have it", || {
        (copies(&left)[0] == 2 && copies(&right)[0] == 1).then_some(())
    });
    assert_eq!((copies(&left), copies(&right)), ([2, 0], [1, 1]));
}

/// Nobody is to paste something old without knowing why. Once is enough.
#[test]
fn a_refused_copy_is_said_once() -> Tested {
    let server = configured("[defaults]\nclipboard-write = \"deny\"\n")?;
    let script =
        format!("printf ready; read go; {COPIES}; read go; {COPIES}; echo; echo twice; exec cat");
    let (_client, _, mut desk) = desk_with(&server, quiet(&script));
    desk.types(b"\r");
    desk.shows("did not reach the clipboard");
    desk.types(b"\r");
    desk.shows("twice");
    desk.until("it is not said again", |screen| {
        !screen.iter().any(|line| line.contains("did not reach"))
    });
    assert!(!desk.was_written(COPIED));
    Ok(())
}

const QUESTION: &str = "wants to set the clipboard";

/// Allow it, once that is possible.
fn allows(desk: &mut Desk) {
    std::thread::sleep(Duration::from_millis(600));
    desk.types(b"y");
}

fn asks_no_more(desk: &Desk) {
    desk.until("no question", |screen| {
        !screen.iter().any(|line| line.contains(QUESTION))
    });
}

/// Copies `one`, `two` and so on, one for each Enter, and says `copied-one`.
fn copies_each(words: &[(&str, &str)]) -> Opening {
    let copies = words.iter().map(|(word, base64)| {
        format!("read go; printf '\\033]52;c;{base64}\\007'; echo copied-{word}; ")
    });
    let copies: String = copies.collect();
    quiet(&format!("printf ready; {copies}exec cat"))
}

const ONE: &str = "\x1b]52;c;b25l\x07";
const TWO: &str = "\x1b]52;c;dHdv\x07";

#[test]
fn a_copy_that_is_asked_about_is_the_persons_choice() -> Tested {
    let server = configured("[defaults]\nclipboard-write = \"ask\"\n")?;
    let (_client, _, mut desk) =
        desk_with(&server, copies_each(&[("one", "b25l"), ("two", "dHdv")]));
    desk.types(b"\r");
    desk.shows(QUESTION);
    assert!(!desk.was_written(ONE));
    // Enter is for no, unless the person goes to the other button.
    desk.types(b"\r");
    asks_no_more(&desk);
    desk.types(b"\r");
    desk.shows(QUESTION);
    allows(&mut desk);
    asks_no_more(&desk);
    until("the copy", || desk.was_written(TWO).then_some(()));
    assert!(!desk.was_written(ONE));
    assert_eq!(desk.times_written(TWO), 1);
    desk.detaches();
    Ok(())
}

/// The question never takes the place of what the person does. Of what comes
/// meanwhile only the newest copy is asked about.
#[test]
fn of_the_copies_meanwhile_the_newest_is_asked_about() -> Tested {
    let server = configured("[defaults]\nclipboard-write = \"ask\"\n")?;
    let (mut client, block, mut desk) =
        desk_with(&server, copies_each(&[("one", "b25l"), ("two", "dHdv")]));
    desk.types(b"\x01:");
    desk.shows("Commands");
    let typing = client.open_view(block, Some((80, 24)));
    client.type_in(typing, "\n\n");
    client.shows(typing, "copied-two");
    // The palette is still there, and takes what is typed.
    desk.types(b"split right");
    desk.shows("split right");
    assert!(!desk.screen().concat().contains(QUESTION));
    desk.types(b"\x1b");
    desk.shows(QUESTION);
    allows(&mut desk);
    asks_no_more(&desk);
    until("the copy", || desk.was_written(TWO).then_some(()));
    assert!(!desk.was_written(ONE));
    desk.detaches();
    Ok(())
}

/// Nor does it come in copy mode, or between the prefix and its key.
#[test]
fn a_copy_is_asked_about_after_copy_mode_and_the_prefix() -> Tested {
    for begins in [b"\x01[".as_slice(), b"\x01"] {
        let server = configured("[defaults]\nclipboard-write = \"ask\"\n")?;
        let (mut client, block, mut desk) = desk_with(&server, copies_each(&[("one", "b25l")]));
        desk.types(begins);
        // The keys are read before the copy is made: it takes someone else.
        std::thread::sleep(Duration::from_millis(200));
        let typing = client.open_view(block, Some((80, 24)));
        client.type_in(typing, "\n");
        client.shows(typing, "copied-one");
        std::thread::sleep(Duration::from_millis(200));
        assert!(!desk.screen().concat().contains(QUESTION));
        desk.types(b"\x1b");
        desk.shows(QUESTION);
        allows(&mut desk);
        asks_no_more(&desk);
        until("the copy", || desk.was_written(ONE).then_some(()));
        desk.detaches();
    }
    Ok(())
}
