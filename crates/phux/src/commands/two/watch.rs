//! `phux watch` and `phux on`: subscribe, then one line per change.
//! What is already true does not meet `--until`, as in 1.x.

mod lines;
mod reading;

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use phux_client::blocks::LinkError;
use phux_client::wait::FIRST_READ_FLOOR;
use phux_protocol::v2::Match;
use phux_protocol::v2::server::ToClient;
use serde_json::Value;

use self::lines::{Line, OF_BLOCK, OF_SESSION};
use self::reading::Reading;
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Two, codes, without};
use crate::commands::watch::on::{HANDLER_TIMEOUT, handle};
use crate::commands::{OnArgs, WatchArgs};
use crate::exit_codes::EXIT_WAIT_TIMEOUT;

pub(super) async fn watch(mut two: Two, args: WatchArgs) -> Done {
    without(&[("--after", args.after.is_some())])?;
    let found = watched(&mut two, args.session.as_deref(), args.all).await?;
    known(&mut two, &args.until, found.as_ref()).await?;
    let timeout = args
        .timeout
        .map(|time| Duration::from_secs(time.secs_ceil()));
    let until = Until {
        words: args.until,
        timeout,
        deadline: timeout.map(|timeout| Instant::now() + timeout.max(FIRST_READ_FLOOR)),
    };
    follow(two, found, &until, None).await
}

pub(super) async fn on(mut two: Two, args: OnArgs) -> Done {
    let found = watched(&mut two, args.target.as_deref(), false).await?;
    known(&mut two, std::slice::from_ref(&args.event), found.as_ref()).await?;
    let handler = Handler {
        event: args.event,
        command: args.command,
    };
    let forever = Until::default();
    follow(two, found, &forever, Some(&handler)).await
}

/// The one block to follow, or `None` for all there are.
async fn watched(two: &mut Two, target: Option<&str>, all: bool) -> Result<Option<Match>, Refusal> {
    if all {
        return Ok(None);
    }
    Ok(Some(two.block_or_shown(target).await?))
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
async fn known(two: &mut Two, until: &[String], of: Option<&Match>) -> Result<(), Refusal> {
    let more: &[&str] = if of.is_none() { OF_SESSION } else { &[] };
    let words = [OF_BLOCK, more].concat();
    if until.iter().all(|word| words.contains(&word.as_str())) {
        return Ok(());
    }
    let mut words: Vec<_> = words.into_iter().map(str::to_owned).collect();
    words.extend(declared(two, of).await?);
    let Some(word) = until.iter().find(|word| !words.contains(word)) else {
        return Ok(());
    };
    let only_of_all = OF_SESSION.contains(&word.as_str());
    let (why, remedy) = if only_of_all {
        let why = format!("'{word}' is not of one pane");
        (why, "add `--all` to `phux watch`".to_owned())
    } else {
        let why = format!("'{word}' is not an event this stream emits");
        (why, format!("use one of: {}", words.join(", ")))
    };
    let code = codes::UNKNOWN_EVENT_NAME;
    Err(Refusal::new(code, why, remedy, EXIT_USAGE))
}

/// The events that a creator says its blocks have, of whatever kind they are.
async fn declared(two: &mut Two, of: Option<&Match>) -> Result<BTreeSet<String>, Refusal> {
    let flavors: Vec<_> = match of {
        Some(found) => two.declared(found).await?.into_iter().collect(),
        None => {
            let creators = two.link.creators().await?;
            let declared = creators.into_iter().filter_map(|one| one.declared.clone());
            declared.flat_map(|one| one.flavors.clone()).collect()
        }
    };
    let events = flavors.iter().flat_map(|flavor| &flavor.events);
    Ok(events.map(|event| event.name.clone()).collect())
}

async fn follow(
    mut two: Two,
    found: Option<Match>,
    until: &Until,
    handler: Option<&Handler>,
) -> Done {
    let all = found.is_none();
    let mut reading = Reading::start(&mut two.link, found.as_ref()).await?;
    let mut closed = false;
    loop {
        let message = match next(&mut two, until.deadline).await {
            Next::Message(message) => message,
            Next::Stop => return Ok(ExitCode::SUCCESS),
            Next::TimedOut => return Err(timed_out(until)),
            Next::Gone(err) => return ended(err, &until.words, closed),
        };
        for line in reading.hear(&mut two.link, message).await? {
            closed |= !all && matches!(line.word.as_str(), "pane_closed" | "exited");
            say(&line, handler, two.json).await?;
            if until.words.contains(&line.word) {
                return Ok(ExitCode::SUCCESS);
            }
        }
        if closed && until.words.is_empty() {
            return Ok(ExitCode::SUCCESS);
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
    Message(ToClient),
    Stop,
    TimedOut,
    Gone(LinkError),
}

async fn next(two: &mut Two, deadline: Option<Instant>) -> Next {
    let slept = async {
        match deadline {
            Some(at) => tokio::time::sleep(at.saturating_duration_since(Instant::now())).await,
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => Next::Stop,
        () = slept => Next::TimedOut,
        message = two.link.next() => match message {
            Ok(message) => Next::Message(message),
            Err(err) => Next::Gone(err),
        },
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
        "raise `--timeout`, or read the pane with `phux snapshot`",
        EXIT_WAIT_TIMEOUT,
    )
}

fn ended(err: LinkError, until: &[String], closed: bool) -> Done {
    if until.is_empty() && closed {
        return Ok(ExitCode::SUCCESS);
    }
    if until.is_empty() {
        return Err(Refusal::from(err));
    }
    Err(Refusal::new(
        codes::STREAM_ENDED,
        format!(
            "the server closed the event stream before {} arrived",
            until.join(" or ")
        ),
        "`phux ls` shows what is left",
        EXIT_FAILURE,
    ))
}

async fn run_handler(argv: &[OsString], body: &Value) -> Result<(), Refusal> {
    let line = body.to_string();
    let handled = handle(argv, line, HANDLER_TIMEOUT).await;
    handled.map_err(|why| Refusal::new(codes::CLI_ERROR, why, "", EXIT_FAILURE))
}
