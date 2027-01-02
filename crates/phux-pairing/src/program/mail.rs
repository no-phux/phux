//! Mail and claims that go to another computer, for the command line, which has
//! no network of its own.
//!
//! - `mail-to-hub --within MS [--dials MS]`: one line for the work store of the hub that this
//!   computer joined, and the line that it says to that.
//! - `joined`: the computers whose mail is here, as they joined this one.

use std::io::{BufRead as _, Read as _};
use std::os::fd::AsFd as _;
use std::process::ExitCode;
use std::time::Duration;

use phux_client::attach::connection::install_deadline;
use phux_client::hub_mail::hub_link;
use phux_edge::workload::{WorkloadPaths, WorkloadRegistry};
use phux_work::Exchange as _;
use serde_json::json;

use super::words::Words;
use super::{Secrets, answers, fails};
use crate::commands::json_err::codes;
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

/// Nothing was sent, so nothing has to be looked for there.
const NOT_ASKED: &str = "hub_not_asked";
/// It was asked, and gone before it answered. A wait may ask again.
const LOST: &str = "hub_lost";
/// What the store there reads of a line.
const LINE: u64 = 1 << 20;
/// Nobody waits for mail longer than an hour.
const LONGEST: Duration = Duration::from_hours(2);

/// Nothing is taken there for a caller that closes its end before the answer.
pub(super) fn to_hub(mut words: Words, _: Secrets) -> Result<ExitCode, String> {
    let within = words.needs("--within")?.parse().map(Duration::from_millis);
    let within = within.ok().filter(|within| *within <= LONGEST);
    let within = within.ok_or("`--within` takes milliseconds, two hours at most")?;
    if let Some(most) = words.number("--dials")? {
        install_deadline(Some(Duration::from_millis(most)));
    }
    words.end()?;
    let link = match hub_link() {
        Ok(Some(link)) => link,
        Ok(None) => return Ok(answers(&json!({"hub": null}))),
        Err(why) => {
            return Ok(fails(
                codes::INVALID_CONFIG,
                &why,
                "fix the [[uplink]] entry `phux host join` wrote, or join again",
                EXIT_USAGE,
            ));
        }
    };
    let request = asked()?;
    let caller = std::io::stdin();
    Ok(
        match link.exchange(&request, within, Some(caller.as_fd())) {
            Ok(reply) => answers(&json!({"hub": link.hub(), "reply": reply.trim_end()})),
            Err(why @ phux_work::Error::NotAsked(_)) => fails(
                NOT_ASKED,
                &why.to_string(),
                "see that the hub runs, and that it still knows this computer",
                EXIT_FAILURE,
            ),
            Err(why) => fails(
                if matches!(why, phux_work::Error::HubLost(_)) {
                    LOST
                } else {
                    codes::MISSION_STORE
                },
                &why.to_string(),
                "the hub may have done it; ask it again with the same operation id, never with a new one",
                EXIT_FAILURE,
            ),
        },
    )
}

/// One whole line from the caller, who says nothing more.
fn asked() -> Result<String, String> {
    let mut line = Vec::new();
    let read = std::io::stdin()
        .lock()
        .take(LINE)
        .read_until(b'\n', &mut line);
    read.map_err(|why| format!("nothing was asked: {why}"))?;
    if line.last() != Some(&b'\n') {
        return Err(format!(
            "`mail-to-hub` reads one line of {LINE} bytes at most"
        ));
    }
    String::from_utf8(line).map_err(|_| "the line is no text".to_owned())
}

/// Those whose key still opens the store here, as the listener asks for.
pub(super) fn joined(words: Words, _: Secrets) -> Result<ExitCode, String> {
    words.end()?;
    let registry = match WorkloadRegistry::load(&WorkloadPaths::from_env().registry) {
        Ok(registry) => registry,
        Err(why) => {
            return Ok(fails(
                codes::WORKLOAD,
                &format!("could not read which machines joined: {why}"),
                "`phux workload list` shows the keys of this computer",
                EXIT_FAILURE,
            ));
        }
    };
    let now = jiff::Timestamp::now().as_second();
    let live = registry.credentials().iter();
    let mut names: Vec<&str> = live
        .filter(|credential| credential.is_active_at(now))
        .filter_map(|credential| credential.satellite())
        .collect();
    names.sort_unstable();
    names.dedup();
    Ok(answers(&json!({"joined": names})))
}
