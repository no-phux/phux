//! `phux watch` and `phux on`: subscribe, then one line per change.
//! What is already true does not meet `--until`, as in 1.x.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use phux_client::blocks::LinkError;
use phux_client::wait::FIRST_READ_FLOOR;
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::ToClient;
use phux_protocol::v2::{Activity, Change, Outcome};
use serde_json::{Value, json};

use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Two, codes, not_yet, without};
use crate::commands::watch::on::{HANDLER_TIMEOUT, handle};
use crate::commands::{OnArgs, WatchArgs};
use crate::exit_codes::EXIT_WAIT_TIMEOUT;
use crate::output::quoted;

/// Words this stream prints. An unknown `--until` is refused with this list.
const WORDS: &[&str] = &[
    "asked",
    "cwd_changed",
    "done",
    "exited",
    "idle",
    "killed",
    "needs_you",
    "pane_closed",
    "pane_spawned",
    "title_changed",
    "working",
];

/// What was already true when the watch began, so a later change is told
/// apart from it.
struct Had {
    blocks: BTreeSet<wire::BlockKey>,
    activity: Option<&'static str>,
    title: Option<String>,
    directory: Option<String>,
    outcome: Option<&'static str>,
}

struct Line {
    word: &'static str,
    human: String,
    json: Value,
}

pub(super) async fn watch(two: Two, args: WatchArgs) -> Done {
    without(&[("--all", args.all), ("--after", args.after.is_some())])?;
    known(&args.until)?;
    let Some(target) = args.session else {
        return Err(not_yet("`phux watch` without a target"));
    };
    let until = args.until;
    let timeout = args
        .timeout
        .map(|time| Duration::from_secs(time.secs_ceil()));
    follow(two, &target, &until, timeout, None).await
}

pub(super) async fn on(two: Two, args: OnArgs) -> Done {
    known(std::slice::from_ref(&args.event))?;
    let Some(target) = args.target else {
        return Err(not_yet("`phux on` without a target"));
    };
    follow(two, &target, &[], None, Some((args.event, args.command))).await
}

fn known(until: &[String]) -> Result<(), Refusal> {
    let unknown = until.iter().find(|word| !WORDS.contains(&word.as_str()));
    let Some(word) = unknown else {
        return Ok(());
    };
    Err(Refusal::new(
        codes::UNKNOWN_EVENT_NAME,
        format!("'{word}' is not an event this stream emits"),
        format!("use one of: {}", WORDS.join(", ")),
        EXIT_USAGE,
    ))
}

async fn follow(
    mut two: Two,
    target: &str,
    until: &[String],
    timeout: Option<Duration>,
    handler: Option<(String, Vec<OsString>)>,
) -> Done {
    let deadline = timeout.map(|timeout| Instant::now() + timeout.max(FIRST_READ_FLOOR));
    let found = two.block(target).await?;
    let session = phux_client::blocks::same(&found.session).map_err(LinkError::from)?;
    two.link.watch(session).await?;
    let key = found.block.block;
    let at = format!("@{}", found.alias.0);
    let mut had = had_of(&two, key);
    let mut closed = false;
    loop {
        if deadline.is_some_and(|at| Instant::now() >= at) {
            return Err(timed_out(until, timeout));
        }
        let message = next(&mut two, deadline).await;
        let message = match message {
            Next::Event(message) => message,
            Next::Stop => return Ok(ExitCode::SUCCESS),
            Next::TimedOut => return Err(timed_out(until, timeout)),
            Next::Gone(err) => return ended(err, until, closed),
        };
        let ToClient::EventSent(event) = message else {
            continue;
        };
        let Some(change) = event.event.change.known() else {
            continue;
        };
        if !about(change, key) {
            continue;
        }
        for line in lines(change, &mut had, &at) {
            closed |= line.word == "pane_closed" || line.word == "exited";
            if let Some((event, command)) = &handler {
                if line.word == event {
                    run_handler(command, &line.json).await?;
                }
            } else {
                print_line(&line, two.json);
            }
            if until.iter().any(|word| word == line.word) {
                return Ok(ExitCode::SUCCESS);
            }
        }
        if handler.is_some() && closed {
            return Ok(ExitCode::SUCCESS);
        }
        if until.is_empty() && handler.is_none() && closed {
            return Ok(ExitCode::SUCCESS);
        }
    }
}

enum Next {
    Event(ToClient),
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
            Ok(message) => Next::Event(message),
            Err(err) => Next::Gone(err),
        },
    }
}

fn had_of(two: &Two, key: wire::BlockKey) -> Had {
    let view = two.link.mirror().view();
    let mut had = Had {
        blocks: BTreeSet::new(),
        activity: None,
        title: None,
        directory: None,
        outcome: None,
    };
    let Some(view) = view else {
        return had;
    };
    for block in view.blocks() {
        if let Ok(wire_key) = phux_client::blocks::same::<wire::BlockKey>(&block.key) {
            had.blocks.insert(wire_key);
        }
    }
    let Some(row) = view.blocks().find(|block| same_key(&block.key, key)) else {
        return had;
    };
    had.outcome = row
        .run
        .as_ref()
        .and_then(|run| run.outcome.as_ref())
        .and_then(phux_core::block::Open::known)
        .and_then(outcome_name_core);
    let Some(live) = view.live_of(row.key) else {
        return had;
    };
    let Some(status) = live.status.as_ref() else {
        return had;
    };
    had.activity = core_activity(status.activity.known());
    had.title.clone_from(&status.title);
    had.directory.clone_from(&status.directory);
    had
}

fn core_activity(activity: Option<&phux_client_core::blocks::Activity>) -> Option<&'static str> {
    match activity? {
        phux_client_core::blocks::Activity::Idle => Some("idle"),
        phux_client_core::blocks::Activity::Working => Some("working"),
        phux_client_core::blocks::Activity::NeedsYou => Some("needs_you"),
        phux_client_core::blocks::Activity::Done => Some("done"),
        phux_client_core::blocks::Activity::Unknown => None,
    }
}

fn about(change: &Change, key: wire::BlockKey) -> bool {
    match change {
        Change::Ask { block, .. }
        | Change::Status { block, .. }
        | Change::Finished { block, .. }
        | Change::BlockGone { block, .. } => *block == key,
        Change::Block(block) => block.key == key,
        _ => false,
    }
}

fn lines(change: &Change, had: &mut Had, at: &str) -> Vec<Line> {
    match change {
        Change::Ask { ask, .. } => vec![asked(at, ask)],
        Change::Finished { .. } => vec![plain(at, "done")],
        Change::BlockGone { left, .. } => vec![gone(at, left.as_deref())],
        Change::Block(block) => block_lines(at, block, had),
        Change::Status { status, .. } => status_lines(at, status, had),
        _ => Vec::new(),
    }
}

fn asked(at: &str, ask: &wire::Ask) -> Line {
    let suggestions = match ask.form.known() {
        Some(wire::AskForm::Choice { options, .. }) => {
            options.iter().map(|option| option.label.clone()).collect()
        }
        _ => Vec::new(),
    };
    line(
        at,
        "asked",
        format!(" {}", quoted(&ask.title)),
        json!({
            "id": ask.id.as_str(),
            "question": ask.title,
            "suggestions": suggestions,
        }),
    )
}

fn gone(at: &str, left: Option<&wire::Kept<wire::Left>>) -> Line {
    let code = left.and_then(|left| exit_code(left.why.known()));
    line(at, "pane_closed", exit_suffix(code), exit_json(code))
}

fn block_lines(at: &str, block: &wire::Block, had: &mut Had) -> Vec<Line> {
    let mut lines = Vec::new();
    if had.blocks.insert(block.key) {
        lines.push(plain(at, "pane_spawned"));
    }
    let word = outcome_of(block);
    if word.is_some() && word != had.outcome {
        had.outcome = word;
        if let Some(word) = word {
            let code = exit_of(block);
            lines.push(line(at, word, exit_suffix(code), exit_json(code)));
        }
    }
    lines
}

fn status_lines(at: &str, status: &wire::Kept<wire::Status>, had: &mut Had) -> Vec<Line> {
    let mut lines = Vec::new();
    let activity = activity_word(&status.activity);
    if activity.is_some() && activity != had.activity {
        had.activity = activity;
        if let Some(word) = activity {
            lines.push(plain(at, word));
        }
    }
    if status.title != had.title {
        had.title.clone_from(&status.title);
        if let Some(title) = &status.title {
            lines.push(line(
                at,
                "title_changed",
                format!(" {}", quoted(title)),
                json!({ "title": title }),
            ));
        }
    }
    if status.directory != had.directory {
        had.directory.clone_from(&status.directory);
        if let Some(cwd) = &status.directory {
            lines.push(line(
                at,
                "cwd_changed",
                format!(" {cwd}"),
                json!({ "cwd": cwd }),
            ));
        }
    }
    lines
}

fn outcome_of(block: &wire::Block) -> Option<&'static str> {
    let outcome = block.run.as_ref()?.outcome.as_ref()?.known()?;
    outcome_name(outcome)
}

const fn outcome_name(outcome: &Outcome) -> Option<&'static str> {
    match outcome {
        Outcome::Exited { .. } => Some("exited"),
        Outcome::Signaled { .. } => Some("killed"),
        _ => None,
    }
}

const fn outcome_name_core(outcome: &phux_core::block::Outcome) -> Option<&'static str> {
    match outcome {
        phux_core::block::Outcome::Exited { .. } => Some("exited"),
        phux_core::block::Outcome::Signaled { .. } => Some("killed"),
        _ => None,
    }
}

fn exit_of(block: &wire::Block) -> Option<i32> {
    match block.run.as_ref()?.outcome.as_ref()?.known()? {
        Outcome::Exited { code } => Some(*code),
        _ => None,
    }
}

fn exit_code(why: Option<&wire::LeftWhy>) -> Option<i32> {
    let wire::LeftWhy::Ended { outcome } = why? else {
        return None;
    };
    match outcome.known()? {
        Outcome::Exited { code } => Some(*code),
        _ => None,
    }
}

fn activity_word(activity: &wire::Open<Activity>) -> Option<&'static str> {
    match activity.known()? {
        Activity::Idle => Some("idle"),
        Activity::Working => Some("working"),
        Activity::NeedsYou => Some("needs_you"),
        Activity::Done => Some("done"),
        Activity::Unknown => None,
    }
}

fn plain(at: &str, word: &'static str) -> Line {
    line(at, word, String::new(), json!({}))
}

fn line(at: &str, word: &'static str, human: String, mut extra: Value) -> Line {
    if let Some(object) = extra.as_object_mut() {
        object.insert("event".to_owned(), word.into());
        object.insert("terminal".to_owned(), at.into());
    }
    Line {
        word,
        human,
        json: extra,
    }
}

fn exit_suffix(code: Option<i32>) -> String {
    code.map_or_else(String::new, |code| format!(" exit={code}"))
}

fn exit_json(code: Option<i32>) -> Value {
    code.map_or_else(|| json!({}), |code| json!({ "exit_code": code }))
}

fn print_line(line: &Line, json: bool) {
    if json {
        if let Ok(text) = serde_json::to_string(&line.json) {
            outln!("{text}");
        }
        return;
    }
    outln!("{}\t{}{}", terminal_of(&line.json), line.word, line.human);
}

fn terminal_of(value: &Value) -> String {
    value["terminal"].as_str().unwrap_or("server").to_owned()
}

fn timed_out(until: &[String], timeout: Option<Duration>) -> Refusal {
    let secs = timeout.map_or(0, |time| time.as_secs());
    let gate = if until.is_empty() {
        String::new()
    } else {
        format!(" waiting for {}", until.join(" or "))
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

fn same_key(core: &phux_core::block::BlockKey, wire: wire::BlockKey) -> bool {
    phux_client::blocks::same::<wire::BlockKey>(core).is_ok_and(|key| key == wire)
}
