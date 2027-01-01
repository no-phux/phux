//! `ticket NAME`: what `phux host ticket` gives to a computer that is to join this
//! one.

use std::process::ExitCode;

use phux_edge::workload::tickets::DEFAULT_TICKET_SECONDS;

use super::words::Words;
use super::{Secrets, answers, refuses};
use crate::commands::host::{TicketMode, ticket};
use crate::exit_codes::EXIT_FAILURE;

/// How many seconds a code may be good for.
const LASTS: std::ops::RangeInclusive<i64> = 60..=24 * 60 * 60;

pub(super) fn run(mut words: Words, _: Secrets) -> Result<ExitCode, String> {
    let hub = words.value("--hub")?;
    let seconds = words.number("--expires-in")?;
    let mode = TicketMode::from_flags(words.is("--mail-only"), false);
    let name = words.one("the name of a computer")?;
    let seconds = seconds.unwrap_or(DEFAULT_TICKET_SECONDS);
    // As `phux host ticket` takes it.
    if !LASTS.contains(&seconds) {
        return Err("a ticket lasts from a minute to a day".to_owned());
    }
    Ok(match ticket(&name, hub.as_deref(), seconds, &mode) {
        Ok(ticket) => answers(&ticket.to_json()),
        Err(why) => refuses(&why, EXIT_FAILURE),
    })
}
