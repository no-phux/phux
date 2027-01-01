//! Somebody types on a phone while their computer goes from the server in Rust to
//! the one in Blood and back, and asks again for what nobody answered.

use std::process::Stdio;
use std::time::Duration;

use super::between::Between;
use super::{PHONE, Paired, Phone, Tested};
use crate::line::Computer;
use crate::way_back::{Programs, installs, is};

/// It writes down all that it reads.
const READS: &str = "stty raw -echo; printf ready >got; cat >>got";

/// By what the program read: each key once, and in order, whichever of the two had
/// it when it was typed, and whichever is asked what became of it.
#[test]
fn what_is_typed_goes_in_once_there_and_back() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let here = programs.computer()?;
    let mut paired = Paired::on(here, Computer::socket, |_| Ok(PHONE.to_owned()))?;
    let between = Between::tcp(paired.web)?;
    let mut phone = Phone::new(paired.target(&format!("wss://{}", between.at))?)?;
    let session = phone.shows();
    phone.is_back();
    let block = phone.opens(session)?;
    let keys = phone.types(block, READS);
    phone.are_done(keys);
    let mut all = "ready".to_owned();
    paired.here.has(&all);
    let pid = paired.server.id();
    for round in 0..8 {
        let next = if round % 2 == 0 {
            &programs.blood
        } else {
            &programs.rust
        };
        // It arrives, and the phone never hears so.
        between.loses_answers();
        let mut line = format!("before{round}.");
        let mut keys = phone.types(block, &line);
        all.push_str(&(line + "\r"));
        paired.here.has(&all);
        installs(&paired.here, next)?;
        let mut upgrade = paired.here.command(&["upgrade", "--json"]);
        let mut upgrade = upgrade.stdout(Stdio::null()).spawn()?;
        let mut n = 0;
        let ended = loop {
            if let Some(ended) = upgrade.try_wait()? {
                break ended;
            }
            n += 1;
            line = format!("{round}.{n}");
            keys.extend(phone.types(block, &line));
            all.push_str(&(line + "\r"));
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(ended.success() && is(pid, next)?, "{round}: {ended}");
        between.changes();
        phone.computer.look();
        phone.is_back();
        phone.are_done(keys);
        paired.here.has(&all);
    }
    drop(phone);
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}
