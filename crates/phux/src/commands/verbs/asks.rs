//! Questions, notes and what a person has looked at.
//!
//! `ask` and `notify` are methods the block's creator declares. A block whose
//! creator has neither refuses the call itself: this does not ask whether the
//! block is a terminal.

use std::process::ExitCode;

use phux_client::blocks::{LinkError, same};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::AskAnswer;
use phux_protocol::v2::server::ToClient;
use phux_protocol::v2::terminal::{
    NOTIFY, NOTIFY_BODY, NoteLevel, Notify, REPORT, REPORT_ARGS, Report,
};
use phux_protocol::v2::{Activity, AskForm, Open, Private, Reply, Verdict};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Server, agent_log, agent_session, agents, codes,
    document, fork, not_here, start, turn, without,
};
use crate::commands::agent::AgentAction;
use crate::commands::agent::action_flags::AnswerFlags;
use crate::commands::{AgentArgs, NoteLevelArg, NotifyArgs};
use crate::output::quoted;

/// `phux notify`. An id is not on this server.
pub(super) async fn notify(mut server: Server, args: NotifyArgs) -> Done {
    let instead = "leave it out: each note stands beside the others";
    without(&[("--id", args.id.is_some(), instead)])?;
    // It is about the block that it was typed in, else about the one in front:
    // a plugin's sidecar is in none.
    let is_outside = args.pane.is_none() && server.own_block().await?.is_none();
    let front = if is_outside {
        server.block_in_front().await?
    } else {
        None
    };
    let found = match front {
        Some(front) => front,
        None => server.block_to_change(args.pane.as_deref()).await?,
    };
    let note = Notify {
        title: args.title.clone(),
        body: args.body.clone(),
        level: Some(level_of(args.level).into()),
    };
    call(&mut server, &found, NOTIFY, NOTIFY_BODY, &note).await?;
    if !server.json {
        return Ok(ExitCode::SUCCESS);
    }
    Ok(crate::output::json(&json!({
        "schema_version": 1,
        "terminal": at_of(found.alias.0),
        "note": note,
    })))
}

const fn level_of(level: NoteLevelArg) -> NoteLevel {
    match level {
        NoteLevelArg::Info => NoteLevel::Info,
        NoteLevelArg::Warn => NoteLevel::Warn,
        NoteLevelArg::Error => NoteLevel::Error,
    }
}

/// `phux agent report-state`, which hooks run.
async fn report(mut server: Server, target: &str, state: &str) -> Done {
    let activity = match state {
        "working" => Activity::Working,
        "blocked" => Activity::NeedsYou,
        "done" => Activity::Done,
        _ => {
            let instead = "say `working`, `blocked` or `done`";
            return Err(not_here(&format!("the state {}", quoted(state)), instead));
        }
    };
    let activity = Open::Known(activity);
    let found = server.block(target).await?;
    let report = Report {
        activity,
        session: None,
    };
    call(&mut server, &found, REPORT, REPORT_ARGS, &report).await?;
    Ok(if server.json {
        crate::output::json(&json!({
            "schema_version": 1,
            "command": "agent report-state",
            "ok": true,
            "lines": [],
        }))
    } else {
        ExitCode::SUCCESS
    })
}

/// `phux agent`: what an agent is, what it asks, and what it does in a page.
pub(super) async fn agent(mut server: Server, args: AgentArgs) -> Done {
    match args.action {
        AgentAction::List { flags } => {
            server.json |= flags.json;
            agents::list(server, &flags).await
        }
        AgentAction::Show { target, json } => {
            server.json |= json;
            agents::show(server, target.as_deref()).await
        }
        // An agent has one source here, and showing it says which.
        AgentAction::Explain { flags } => {
            server.json |= flags.json;
            agents::show(server, flags.target.as_deref()).await
        }
        AgentAction::Start { name, flags, args } => {
            server.json |= flags.json;
            start::run(server, &name, &flags, &args).await
        }
        AgentAction::Set { target, flags } => {
            server.json |= flags.json;
            agents::set(server, target.as_deref(), &flags).await
        }
        AgentAction::Clear { target, json } => {
            server.json |= json;
            agents::clear(server, target.as_deref()).await
        }
        AgentAction::ReportState {
            target,
            state,
            json,
        } => {
            server.json |= json;
            report(server, &target, &state).await
        }
        AgentAction::Wait { target, flags } => {
            server.json |= flags.json;
            turn::wait(server, target.as_deref(), &flags).await
        }
        AgentAction::Prompt {
            target,
            text,
            flags,
        } => {
            server.json |= flags.json;
            turn::prompt(server, &target, &text, &flags).await
        }
        AgentAction::SendKeys {
            target,
            keys,
            flags,
        } => {
            server.json |= flags.json;
            turn::send_keys(server, &target, &keys, &flags).await
        }
        AgentAction::Fork {
            target, tab, json, ..
        } => {
            server.json |= json;
            fork::run(server, &target, tab).await
        }
        AgentAction::Session { action } => agent_session::session(server, action).await,
        AgentAction::Emit { target, flags } => {
            server.json |= flags.json;
            agent_log::emit(server, &target, &flags).await
        }
        AgentAction::Log { target, flags } => {
            server.json |= flags.json;
            agent_log::log(server, &target, &flags).await
        }
        AgentAction::Questions { target } => questions(server, &target).await,
        AgentAction::Answer { target, flags } => answer(server, &target, &flags).await,
        action => document::agent(server, action).await,
    }
}

async fn questions(mut server: Server, target: &str) -> Done {
    let (at, asks) = open_asks(&mut server, target).await?;
    let questions: Vec<_> = asks.iter().map(question_json).collect();
    Ok(crate::output::json(&json!({
        "schema_version": 1,
        "terminal": at,
        "questions": questions,
    })))
}

async fn answer(mut server: Server, target: &str, flags: &AnswerFlags) -> Done {
    let (id, choice, text) = (flags.id.as_str(), flags.choice, flags.text.as_deref());
    if choice.is_none() && text.is_none() {
        return Err(Refusal::new(
            codes::ANSWER_REFUSED,
            "say which answer, with --choice or --text",
            "nothing was typed",
            EXIT_USAGE,
        ));
    }
    let (at, asks) = open_asks(&mut server, target).await?;
    let ask = asks.iter().find(|ask| ask.id.as_str() == id);
    let is_seen = |ask: &&wire::Ask| flags.revision.is_none_or(|seen| seen == ask.revision);
    let Some(ask) = ask.filter(is_seen) else {
        return Err(not_asked(&at, id, &asks));
    };
    let reply = reply_for(ask, choice, text, flags.allow_unlisted)?;
    let is_custom = matches!(
        &reply,
        Reply::Choice {
            custom: Some(_),
            ..
        }
    );
    let source = match choice {
        Some(_) => "choice",
        None if is_custom => "unlisted",
        None => "text",
    };
    let found = server.block(target).await?;
    let operation = wire::OperationId::from_bytes(*Uuid::new_v4().as_bytes());
    let request_id = server.link.number();
    let message = AskAnswer {
        request_id,
        caller: None,
        block: found.block,
        ask: ask.id.clone(),
        revision: ask.revision,
        operation,
        reply: Box::new(Private(wire::Open::Known(reply))),
        asked_by: None,
    };
    server.link.send(message).await?;
    let answered = server
        .link
        .answer(request_id, |message| match message {
            ToClient::Answered(answered) if answered.request_id == request_id => Some(answered),
            _ => None,
        })
        .await?;
    if answered.verdict == Verdict::TooLate {
        // It may have changed since it was read above.
        let asks = open_asks(&mut server, target).await;
        let asks = asks.map_or_default(|(_, asks)| asks);
        let is_new = |now: &wire::Ask| now.id == ask.id && now.revision != ask.revision;
        if asks.iter().any(is_new) {
            return Err(not_asked(&at, id, &asks));
        }
    }
    let said = shown(ask, choice, text);
    verdict(
        &at,
        ask,
        (&said, source),
        &operation,
        answered.verdict,
        answered.why,
        flags.json,
    )
}

/// The question that was read is not open. Says which ones are, so that nobody
/// takes one for the other.
fn not_asked(at: &str, id: &str, now: &[wire::Ask]) -> Refusal {
    let title = |ask: &wire::Ask| quoted(&ask.title);
    let message = match now.iter().find(|ask| ask.id.as_str() == id) {
        Some(ask) => format!(
            "{at} changed its question {}: it now asks {}",
            quoted(id),
            title(ask)
        ),
        None if now.is_empty() => format!("{at} is not asking {}", quoted(id)),
        None => {
            let titles: Vec<_> = now.iter().map(title).collect();
            format!(
                "{at} is not asking {}: it now asks {}",
                quoted(id),
                titles.join(" and ")
            )
        }
    };
    let hint = format!("nothing was typed; `phux agent questions {at}` lists what is open");
    Refusal::new(codes::NO_ACTIVE_ASK, message, hint, EXIT_USAGE)
}

fn shown(ask: &wire::Ask, choice: Option<usize>, text: Option<&str>) -> String {
    if let Some(text) = text {
        return text.to_owned();
    }
    let Some(n) = choice else {
        return String::new();
    };
    let Some(AskForm::Choice { options, .. }) = ask.form.known() else {
        return n.to_string();
    };
    options
        .get(n.saturating_sub(1))
        .map_or_else(|| n.to_string(), |option| option.label.clone())
}

fn verdict(
    at: &str,
    ask: &wire::Ask,
    (said, source): (&str, &str),
    operation: &wire::OperationId,
    verdict: Verdict,
    why: Option<String>,
    json: bool,
) -> Done {
    if let Some(refusal) = not_taken(at, verdict, why) {
        return Err(refusal);
    }
    if !json {
        outln!("answered {} on {at}: {said}", quoted(&ask.title));
        return Ok(ExitCode::SUCCESS);
    }
    Ok(crate::output::json(&json!({
        "schema_version": 1,
        "terminal": at,
        "ask": question_json(ask),
        "answer": said,
        "source": source,
        "verdict": "taken",
        "delivered": true,
        "operation_id": operation.to_string(),
    })))
}

/// Why an answer was not taken. That nobody can say is no refusal: it may have
/// arrived, so it is not to be sent again.
fn not_taken(at: &str, verdict: Verdict, why: Option<String>) -> Option<Refusal> {
    let (code, message) = match verdict {
        Verdict::Taken => return None,
        Verdict::TooLate => (
            codes::ANSWER_REFUSED,
            format!("{at}: somebody else was first"),
        ),
        Verdict::Refused => (
            codes::ANSWER_REFUSED,
            why.unwrap_or_else(|| format!("{at} refused the answer")),
        ),
        Verdict::Unknown | Verdict::Other(_) => (
            codes::OUTCOME_UNKNOWN,
            format!("{at}: nobody can say whether the answer was taken"),
        ),
    };
    Some(Refusal::new(code, message, "", EXIT_FAILURE))
}

fn reply_for(
    ask: &wire::Ask,
    choice: Option<usize>,
    text: Option<&str>,
    allow_unlisted: bool,
) -> Result<Reply, Refusal> {
    let options = match ask.form.known() {
        Some(AskForm::Choice { options, .. }) => options.as_slice(),
        Some(AskForm::OpenLink) => {
            return Err(Refusal::new(
                codes::ANSWER_REFUSED,
                "only the person's own client opens a link, so it is answered there",
                "",
                EXIT_FAILURE,
            ));
        }
        _ => &[],
    };
    if let Some(n) = choice {
        let option = n.checked_sub(1).and_then(|n| options.get(n));
        let Some(option) = option else {
            return Err(no_such_choice(n, options.len()));
        };
        return Ok(chosen(&option.id));
    }
    let text = text.unwrap_or_default();
    if let Some(option) = options.iter().find(|option| option.label == text) {
        return Ok(chosen(&option.id));
    }
    if !options.is_empty() && !allow_unlisted {
        return Err(Refusal::new(
            codes::ANSWER_REFUSED,
            format!("{} is not one of the suggestions", quoted(text)),
            "pass --allow-unlisted to send it anyway",
            EXIT_USAGE,
        ));
    }
    if options.is_empty() {
        return Ok(Reply::Text(text.to_owned()));
    }
    Ok(Reply::Choice {
        chosen: [].into(),
        custom: Some(text.to_owned()),
    })
}

fn chosen(id: &str) -> Reply {
    Reply::Choice {
        chosen: [id.to_owned()].into(),
        custom: None,
    }
}

fn no_such_choice(n: usize, len: usize) -> Refusal {
    Refusal::new(
        codes::ANSWER_REFUSED,
        format!("--choice {n} is not one of the {len} suggestions"),
        "suggestions are numbered from 1",
        EXIT_USAGE,
    )
}

async fn open_asks(server: &mut Server, target: &str) -> Result<(String, Vec<wire::Ask>), Refusal> {
    let found = server.block(target).await?;
    let session = same(&found.session).map_err(LinkError::from)?;
    let blocks = server.link.blocks_of(session).await?;
    let view = blocks.iter().find(|one| one.block.key == found.block.block);
    let Some(view) = view else {
        return Err(gone());
    };
    Ok((at_of(found.alias.0), view.asks.clone()))
}

/// `body` is there when the question is longer than its one line, `notes` when
/// a suggestion says more than its label, and `answerable` when nobody can
/// answer it here.
pub(super) fn question_json(ask: &wire::Ask) -> Value {
    let mut question = json!({
        "id": ask.id.as_str(),
        "revision": ask.revision,
        "question": ask.title,
        "suggestions": labels(ask),
    });
    if let Some(body) = &ask.body {
        question["body"] = json!(body);
    }
    let notes: Vec<_> = options(ask).iter().map(|option| &option.note).collect();
    if notes.iter().any(|note| note.is_some()) {
        question["notes"] = json!(notes);
    }
    if !ask.answerable {
        question["answerable"] = json!(false);
    }
    if let Some(link) = &ask.open_in {
        question["link"] = json!(link);
    }
    question
}

fn options(ask: &wire::Ask) -> &[wire::Kept<wire::AskOption>] {
    match ask.form.known() {
        Some(AskForm::Choice { options, .. }) => options,
        _ => &[],
    }
}

fn labels(ask: &wire::Ask) -> Vec<&str> {
    let options = options(ask).iter();
    options.map(|option| option.label.as_str()).collect()
}

pub(super) async fn call(
    server: &mut Server,
    found: &wire::Match,
    method: &str,
    format: &str,
    args: &impl serde::Serialize,
) -> Result<wire::Opaque, Refusal> {
    let args = wire::Opaque::new(format, written(args)?);
    let said = server
        .link
        .call_block(found.block, method, args, false)
        .await;
    said.map_err(Refusal::from)
}

pub(super) fn written(args: &impl serde::Serialize) -> Result<Vec<u8>, Refusal> {
    serde_json::to_vec(args)
        .map_err(|why| Refusal::new(codes::CLI_ERROR, why.to_string(), "", EXIT_FAILURE))
}

/// The block with that number where this went, as it is named from here.
pub(super) fn at_of(alias: u32) -> String {
    crate::commands::attach::far::from_here(alias).to_string()
}

pub(super) fn gone() -> Refusal {
    Refusal::new(codes::NO_SUCH_TARGET, "it has just gone", "", EXIT_FAILURE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_that_may_have_arrived_is_not_called_refused() {
        for (verdict, code) in [
            (Verdict::Taken, None),
            (Verdict::TooLate, Some(codes::ANSWER_REFUSED)),
            (Verdict::Refused, Some(codes::ANSWER_REFUSED)),
            (Verdict::Unknown, Some(codes::OUTCOME_UNKNOWN)),
        ] {
            let refusal = not_taken("@1", verdict, None);
            assert_eq!(refusal.map(|refusal| refusal.err.code), code, "{verdict:?}");
        }
    }
}
