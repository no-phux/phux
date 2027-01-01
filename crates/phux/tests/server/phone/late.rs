//! The way to a computer goes silent and is not closed. Another one is there
//! by then, and what the first one held arrives late.

use std::time::Duration;

use phux_client::blocks::{State, same};
use phux_client_runtime::Target;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{Act, Input};

use super::between::Between;
use super::through::linked_to;
use super::{Block, PHONE, Paired, Phone, Tested};

/// It writes down all that it reads.
const READS: &str = "stty raw -echo; printf ready >got; cat >>got";

/// Each way alone and both, by what the program read and not by what is shown.
#[test]
fn nothing_that_arrives_late_goes_in_twice() -> Tested {
    for (up, down) in [(false, false), (true, false), (false, true)] {
        let mut paired = Paired::new()?;
        let between = Between::tcp(paired.web)?;
        let target = paired.target(&format!("wss://{}", between.at))?;
        let mut phone = Phone::new(target)?;
        let session = phone.shows();
        phone.is_back();
        let block = phone.opens(session)?;
        let keys = phone.types(block, READS);
        phone.are_done(keys);
        paired.here.has("ready");

        if !up {
            between.loses_questions();
        }
        if !down {
            between.loses_answers();
        }
        let first = phone.types(block, "PS1=");
        // All of it is on its way.
        std::thread::sleep(Duration::from_millis(500));
        between.goes_beside();
        phone.computer.look();
        phone.is_back();
        phone.are_done(first);
        paired.here.has("readyPS1=\r");
        let second = phone.types(block, "second");
        phone.are_done(second);
        // Longer than an input may wait for its answer.
        std::thread::sleep(Duration::from_secs(6));
        between.lets_go();
        std::thread::sleep(Duration::from_secs(2));
        let third = phone.types(block, "third");
        phone.are_done(third);
        paired.here.has("readyPS1=\rsecond\rthird\r");
        std::thread::sleep(Duration::from_secs(1));
        paired.here.has("readyPS1=\rsecond\rthird\r");
        paired.here.stops()?;
        paired.server.wait()?;
    }
    Ok(())
}

/// As the desktop app and the terminal client type: into a view, with no name
/// that tells one piece from another.
fn types_in_view(phone: &Phone, block: Block, seq: u64, line: &str) {
    assert!(phone.computer.say(Input {
        stream: block.stream,
        seq,
        act: Act::Typed,
        format: 0,
        bytes: wire::Data(line.as_bytes().to_vec().into()),
    }));
}

/// How much had come of the connection before, as the server says it.
fn came(phone: &Phone) -> Option<u64> {
    match phone.computer.state() {
        State::Here(welcome) => welcome.typed,
        _ => None,
    }
}

/// The program reads already, and the phone is there for the first time.
fn types_in_time_and_again(mut paired: Paired, target: Target, between: &Between) -> Tested {
    paired.here.has("ready");
    let mut phone = Phone::new(target)?;
    let session = phone.shows();
    phone.is_back();
    assert_eq!(came(&phone), None);
    let looks = phone.opens(session)?;
    let key = same(&looks.of.block)?;
    let view = phone.opens_to(key, false)?;
    types_in_view(&phone, view, 1, "one ");
    paired.here.has("readyone ");

    // Nobody came back meanwhile, so what is late still counts.
    between.loses_questions();
    types_in_view(&phone, view, 2, "late ");
    std::thread::sleep(Duration::from_millis(300));
    paired.here.has("readyone ");
    between.is_back();
    paired.here.has("readyone late ");

    between.loses_questions();
    between.loses_answers();
    types_in_view(&phone, view, 3, "two ");
    std::thread::sleep(Duration::from_millis(300));
    between.goes_beside();
    // It hears nothing, and gives the way up by itself.
    phone.is_back();
    // So the person knows that it is to be typed again.
    assert_eq!(came(&phone), Some(2));
    let view = phone.opens_to(key, false)?;
    types_in_view(&phone, view, 1, "two ");
    paired.here.has("readyone late two ");
    between.lets_go();
    std::thread::sleep(Duration::from_secs(2));
    types_in_view(&phone, view, 2, "three ");
    paired.here.has("readyone late two three ");
    std::thread::sleep(Duration::from_secs(1));
    paired.here.has("readyone late two three ");

    // Another program takes over there, and knows it as well.
    paired.here.does(&["upgrade", "--json"])?;
    phone.is_back();
    assert_eq!(came(&phone), Some(2));
    drop(phone);
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}

/// Who comes back and types it again is not answered by what the way before
/// still brings.
#[test]
fn what_a_silent_way_held_is_not_typed_once_its_phone_is_back() -> Tested {
    for scheme in ["wss", "quic"] {
        let paired = Paired::new()?;
        paired.here.does(&["send-keys", "@1", READS, "Enter"])?;
        let between = match scheme {
            "wss" => Between::tcp(paired.web)?,
            _ => Between::udp(paired.quic)?,
        };
        let target = paired.target(&format!("{scheme}://{}", between.at))?;
        types_in_time_and_again(paired, target, &between)?;
    }
    Ok(())
}

/// The computer there has never heard of the phone's own network.
#[test]
fn what_a_silent_way_held_is_not_typed_on_a_linked_computer_either() -> Tested {
    let reads = |home: &std::path::Path| {
        let script = format!("cd '{}'; {READS}", home.display());
        vec!["/bin/sh".to_owned(), "-c".to_owned(), script]
    };
    let (paired, far) = linked_to(PHONE, reads)?;
    let between = Between::tcp(paired.web)?;
    let target = paired.target(&format!("wss://{}", between.at))?;
    types_in_time_and_again(paired, target.behind("box".to_owned()), &between)?;
    drop(far);
    Ok(())
}
