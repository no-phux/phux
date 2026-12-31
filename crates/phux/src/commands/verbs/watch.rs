//! `phux watch` and `phux on`: subscribe, then one line per change.
//! What is already true does not meet `--until`, as in 1.x.

mod lines;
mod reading;
mod views;

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use phux_client::blocks::LinkError;
use phux_client::wait::FIRST_READ_FLOOR;
use phux_protocol::v2::Match;
use serde_json::Value;

use self::lines::{Line, OF_BLOCK, OF_SESSION};
use self::reading::Reading;
use self::views::OF_CLIENT;
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Server, codes, without};
use crate::commands::watch::on::{HANDLER_TIMEOUT, handle};
use crate::commands::{OnArgs, WatchArgs};
use crate::exit_codes::EXIT_WAIT_TIMEOUT;

pub(super) async fn watch(mut server: Server, args: WatchArgs) -> Done {
    let instead = "leave it out, and it tells what happens from now on";
    without(&[("--after", args.after.is_some(), instead)])?;
    let found = watched(
        &mut server,
        args.session.as_deref(),
        args.all || args.clients,
    )
    .await?;
    if args.clients {
        known_of_clients(&args.until)?;
    } else {
        known(&mut server, &args.until, found.as_ref()).await?;
    }
    let timeout = args
        .timeout
        .map(|time| Duration::from_secs(time.secs_ceil()));
    let until = Until {
        words: args.until,
        timeout,
        deadline: timeout.map(|timeout| Instant::now() + timeout.max(FIRST_READ_FLOOR)),
    };
    let reading = Reading::start(&mut server.link, found.as_ref(), args.clients).await?;
    follow(server, reading, found.is_none(), &until, None).await
}

pub(super) async fn on(mut server: Server, args: OnArgs) -> Done {
    let found = watched(&mut server, args.target.as_deref(), false).await?;
    known(
        &mut server,
        std::slice::from_ref(&args.event),
        found.as_ref(),
    )
    .await?;
    let handler = Handler {
        event: args.event,
        command: args.command,
    };
    let forever = Until::default();
    let reading = Reading::start(&mut server.link, found.as_ref(), false).await?;
    follow(server, reading, found.is_none(), &forever, Some(&handler)).await
}

/// The one block to follow, or `None` for all there are.
async fn watched(
    server: &mut Server,
    target: Option<&str>,
    all: bool,
) -> Result<Option<Match>, Refusal> {
    if all {
        return Ok(None);
    }
    Ok(Some(server.block_to_read(target).await?))
}

#[derive(Default)]
struct Until {
    words: Vec<String>,
    timeout: Option<Duration>,
    deadline: Option<Instant>,
}

struct Handler {
    event: String,
    command: Vec<OsString>,
}

/// An event that never comes is refused with those that do.
async fn known(server: &mut Server, until: &[String], of: Option<&Match>) -> Result<(), Refusal> {
    let more: &[&str] = if of.is_none() { OF_SESSION } else { &[] };
    let words = [OF_BLOCK, more].concat();
    if until.iter().all(|word| words.contains(&word.as_str())) {
        return Ok(());
    }
    let mut words: Vec<_> = words.into_iter().map(str::to_owned).collect();
    words.extend(declared(server, of).await?);
    words.sort_unstable();
    words.dedup();
    let Some(word) = until.iter().find(|word| !words.contains(word)) else {
        return Ok(());
    };
    if OF_CLIENT.contains(&word.as_str()) {
        let why = format!("'{word}' is of what clients show");
        return Err(unknown(why, "`phux watch --clients` tells it".to_owned()));
    }
    let only_of_all = OF_SESSION.contains(&word.as_str());
    let (why, remedy) = if only_of_all {
        let why = format!("'{word}' is not of one pane");
        (why, "`phux watch --all` tells it".to_owned())
    } else {
        let why = format!("'{word}' is not an event this stream emits");
        (why, format!("use one of: {}", words.join(", ")))
    };
    Err(unknown(why, remedy))
}

fn known_of_clients(until: &[String]) -> Result<(), Refusal> {
    let mut until = until.iter();
    let Some(word) = until.find(|word| !OF_CLIENT.contains(&word.as_str())) else {
        return Ok(());
    };
    let why = format!("'{word}' is not of what clients show");
    let remedy = format!("with `--clients`, use: {}", OF_CLIENT.join(", "));
    Err(unknown(why, remedy))
}

fn unknown(why: String, remedy: String) -> Refusal {
    Refusal::new(codes::UNKNOWN_EVENT_NAME, why, remedy, EXIT_USAGE)
}

/// The events that a creator says its blocks have, of whatever kind they are.
async fn declared(server: &mut Server, of: Option<&Match>) -> Result<BTreeSet<String>, Refusal> {
    let flavors: Vec<_> = if let Some(found) = of {
        server.declared(found).await?.into_iter().collect()
    } else {
        let creators = server.link.creators().await?;
        let declared = creators.into_iter().filter_map(|one| one.known.declared);
        declared.flat_map(|one| one.flavors).collect()
    };
    let events = flavors.iter().flat_map(|flavor| &flavor.events);
    Ok(events.map(|event| event.name.clone()).collect())
}

async fn follow(
    mut server: Server,
    mut reading: Reading,
    all: bool,
    until: &Until,
    handler: Option<&Handler>,
) -> Done {
    let (mut is_over, mut is_gone) = (false, false);
    loop {
        let lines = match next(&mut server, &mut reading, until.deadline).await {
            Next::Lines(lines) => lines,
            Next::Stop => return Ok(ExitCode::SUCCESS),
            Next::TimedOut => return Err(timed_out(until)),
            Next::Failed(why) if !why.is_lost() || until.words.is_empty() => return Err(why.into()),
            Next::Failed(_) => return Err(too_soon("the server closed the event stream", until)),
        };
        for line in lines {
            is_gone |= !all && line.word == "pane_closed";
            is_over |= is_gone || !all && line.word == "exited";
            say(&line, handler, server.json).await?;
            if until.words.contains(&line.word) {
                return Ok(ExitCode::SUCCESS);
            }
        }
        if is_over && until.words.is_empty() {
            return Ok(ExitCode::SUCCESS);
        }
        if is_gone {
            return Err(too_soon("the pane closed", until));
        }
    }
}

async fn say(line: &Line, handler: Option<&Handler>, json: bool) -> Result<(), Refusal> {
    match handler {
        None => line.print(json),
        Some(handler) if handler.event == line.word => {
            run_handler(&handler.command, &line.json).await?;
        }
        Some(_) => {}
    }
    Ok(())
}

enum Next {
    Lines(Vec<Line>),
    Stop,
    TimedOut,
    Failed(LinkError),
}

async fn next(server: &mut Server, reading: &mut Reading, deadline: Option<Instant>) -> Next {
    let slept = async {
        match deadline {
            Some(at) => tokio::time::sleep(at.saturating_duration_since(Instant::now())).await,
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => Next::Stop,
        () = slept => Next::TimedOut,
        lines = hear(server, reading) => lines.map_or_else(Next::Failed, Next::Lines),
    }
}

/// What the next message tells. A server that is replaced or started again
/// meanwhile is read once more, and that tells what is different.
async fn hear(server: &mut Server, reading: &mut Reading) -> Result<Vec<Line>, LinkError> {
    let told = async {
        let message = server.link.next().await?;
        reading.hear(&mut server.link, message).await
    };
    let why = match told.await {
        Err(why) if why.is_lost() => why,
        told => return told,
    };
    server.link = server.next_server().await.ok_or(why)?;
    match reading.listen(&mut server.link).await {
        // The next call finds out as well.
        Err(why) if why.is_lost() => Ok(Vec::new()),
        listens => listens.map(|()| Vec::new()),
    }
}

fn timed_out(until: &Until) -> Refusal {
    let secs = until.timeout.map_or(0, |time| time.as_secs());
    let gate = if until.words.is_empty() {
        String::new()
    } else {
        format!(" waiting for {}", until.words.join(" or "))
    };
    Refusal::new(
        codes::TIMED_OUT,
        format!("watch timed out after {secs}s{gate}"),
        "wait longer with `--timeout`, or see with `phux ls` what is there",
        EXIT_WAIT_TIMEOUT,
    )
}

/// `what` happened, and none of the events can come any more.
fn too_soon(what: &str, until: &Until) -> Refusal {
    Refusal::new(
        codes::STREAM_ENDED,
        format!("{what} before {} arrived", until.words.join(" or ")),
        "`phux ls` shows what is left",
        EXIT_FAILURE,
    )
}

async fn run_handler(argv: &[OsString], body: &Value) -> Result<(), Refusal> {
    let line = body.to_string();
    let handled = handle(argv, line, HANDLER_TIMEOUT).await;
    handled.map_err(|why| Refusal::new(codes::CLI_ERROR, why, "", EXIT_FAILURE))
}
