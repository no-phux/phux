//! The way to a computer goes silent and is not closed. Another one is there
//! by then, and what the first one held arrives late.

use std::time::Duration;

use super::between::Between;
use super::{Paired, Phone, Tested};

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
        let keys = phone.types(block, "stty raw -echo; printf ready >got; cat >>got");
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
