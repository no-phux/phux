//! `phux organize`: each tab in the session of the repository
//! that most of it is in, and back.
//!
//! What a block is does not matter, only its folder. Every change is a request
//! of its own that the server can undo. Their names are written down before the
//! first is sent, so a run that was cut short is taken back too.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::ExitCode;

use phux_client::blocks::LinkError;
use phux_client_core::blocks::{Request, SessionView};
use phux_client_runtime::project_identity::discover;
use phux_core::block::{Block, CloseTarget, Home};
use phux_core::{Attrs, SessionKey, SessionLifetime};

use super::{Done, EXIT_FAILURE, EXIT_USAGE, LIST, Refusal, Server, codes};
use crate::commands::OrganizeArgs;
use crate::commands::ls::local_hostname;
use crate::human::printable;
use crate::output::quoted;

mod plan;
mod record;

use plan::{Place, Plan, Seen, Tab};
use record::{Record, Step};

pub(super) async fn run(mut server: Server, args: OrganizeArgs) -> Done {
    if args.undo {
        return undo(server, args.session.as_deref()).await;
    }
    let places = look(&mut server).await?;
    let only = args.session.as_deref();
    if let Some(name) = only.filter(|name| places.iter().all(|place| place.name != *name)) {
        let message = format!("there is no session {}", quoted(name));
        let refusal = Refusal::new(codes::NO_SUCH_TARGET, message, LIST, EXIT_USAGE);
        return Err(refusal);
    }
    let plan = Plan::of(&places, only);
    if !server.json {
        print(&plan, args.dry_run);
    }
    let failures = if args.dry_run || plan.is_empty() {
        Vec::new()
    } else {
        carry_out(&mut server, &plan).await?
    };
    if server.json {
        let code = crate::output::json(&document(&plan, args.dry_run, &failures));
        return Ok(ended(code, &failures));
    }
    Ok(said(&failures))
}

/// Every session of this host with what is on its screen.
async fn look(server: &mut Server) -> Result<Vec<Place>, Refusal> {
    let host = server.host().await?;
    let mut places = Vec::new();
    for line in host.sessions.iter().filter(|line| line.host == host.host) {
        server.watch(line).await?;
        let view = server.view()?;
        let session = view.session();
        let tabs_of =
            |block: &Block| Some((view.tab_of(block.key)?, view.tab_of(block.bound_to?)?));
        let apart = view
            .blocks()
            .filter_map(tabs_of)
            .filter(|(one, other)| one != other);
        let held: HashSet<_> = apart.flat_map(<[_; 2]>::from).collect();
        let tabs = view.tabs().map(|tab| {
            let blocks = tab.layout.blocks().filter_map(|key| view.block(key));
            Tab {
                key: tab.key,
                is_held: held.contains(&tab.key),
                blocks: blocks.map(|block| seen(view, block)).collect(),
            }
        });
        places.push(Place {
            key: session.key,
            name: session.name.clone(),
            is_intake: line.session.key == host.intake,
            repository: session.attrs.repository.as_deref().cloned(),
            tabs: tabs.collect(),
        });
    }
    Ok(places)
}

fn seen(view: &SessionView, block: &Block) -> Seen {
    let live = view.live_of(block.key);
    let folder = live.and_then(|live| live.status.as_ref()?.directory.as_deref());
    let of = match folder.filter(|folder| !folder.is_empty()) {
        _ if block.home != Home::Here => Err("it runs on another computer".to_owned()),
        None => Err("it has no folder".to_owned()),
        Some(folder) => discover(Path::new(folder), &local_hostname(), None)
            .ok_or_else(|| format!("{} is in no repository", printable(folder))),
    };
    Seen {
        label: format!("@{}", block.alias.0),
        of,
    }
}

/// Do all of it. What the server refuses is told, and the rest is done. When it
/// refuses everything, the run before can still be taken back.
async fn carry_out(server: &mut Server, plan: &Plan) -> Result<Vec<String>, Refusal> {
    let changes = plan.moves.len() + plan.renames.len();
    let steps = std::iter::repeat_with(Step::made).take(plan.creates.len());
    let steps = steps.chain(std::iter::repeat_with(Step::changed).take(changes));
    let record = Record {
        host: server.host().await?.host.to_string(),
        steps: steps.collect(),
    };
    let before = Record::load()?;
    record.save()?;
    let mut steps = record.steps.iter();
    let mut failures = Vec::new();
    let mut made = HashMap::new();
    let mut is_changed = false;
    for (name, of) in &plan.creates {
        let attrs = Attrs {
            directory: Some(of.checkout.clone().into()),
            repository: Some(Box::new(of.clone())),
            ..Attrs::default()
        };
        let request =
            Request::create_session(name.clone(), SessionLifetime::Persistent, attrs, &[]);
        let what = format!("session {}", quoted(name));
        let done = do_step(server, steps.next(), &request, &what, &mut failures).await?;
        if let Some(session) = done.and_then(|done| done.session) {
            is_changed = true;
            made.insert(name, SessionKey::from_bytes(*session.as_bytes()));
        }
    }
    for one in &plan.moves {
        let step = steps.next();
        // It was said already that its session could not be made.
        let Some(to) = one.there.or_else(|| made.get(&one.to).copied()) else {
            continue;
        };
        let request = Request::move_tab(one.tab, to, u16::MAX);
        let done = do_step(
            server,
            step,
            &request,
            &one.blocks.join(", "),
            &mut failures,
        )
        .await?;
        is_changed |= done.is_some();
    }
    for one in &plan.renames {
        let request = Request::rename_session(one.session, one.to.clone());
        let what = format!("session {}", quoted(&one.from));
        let done = do_step(server, steps.next(), &request, &what, &mut failures).await?;
        is_changed |= done.is_some();
    }
    if let Some(before) = before.filter(|_| !is_changed) {
        before.save()?;
    }
    Ok(failures)
}

async fn do_step(
    server: &mut Server,
    step: Option<&Step>,
    request: &Request,
    what: &str,
    failures: &mut Vec<String>,
) -> Result<Option<phux_protocol::v2::Applied>, Refusal> {
    let operation = step.map(|step| step.operation);
    match server.make(operation, request).await {
        Ok(done) => Ok(Some(done)),
        Err(why) => note(why, what, failures).map(|()| None),
    }
}

/// A line that broke ends the run. Anything else is about this one alone.
fn note(why: LinkError, what: &str, failures: &mut Vec<String>) -> Result<(), Refusal> {
    if why.is_lost() {
        return Err(why.into());
    }
    failures.push(format!("{what}: {why}"));
    Ok(())
}

fn print(plan: &Plan, is_dry: bool) {
    if plan.is_empty() {
        outln!("Nothing to move.");
    }
    for (name, of) in &plan.creates {
        let (name, checkout) = (printable(name), printable(&of.checkout));
        outln!("new session {name}, for {checkout}");
    }
    for one in &plan.moves {
        let (from, to) = (printable(&one.from), printable(&one.to));
        let why = match (one.belong, one.blocks.len()) {
            (_, 1) => "it is".to_owned(),
            (belong, all) if belong == all => "all of the tab is".to_owned(),
            (belong, all) => format!("{belong} of the {all} in the tab are"),
        };
        let checkout = printable(&one.checkout);
        outln!(
            "{}  {from} -> {to}, as {why} in {checkout}",
            one.blocks.join(", ")
        );
    }
    for one in &plan.renames {
        let (from, to) = (printable(&one.from), printable(&one.to));
        outln!("session {from} -> {to}, as all in it is of that repository");
    }
    for stay in &plan.stays {
        let (blocks, session) = (stay.blocks.join(", "), printable(&stay.session));
        outln!("{blocks}  stays in {session}: {}", stay.why);
    }
    if is_dry && !plan.is_empty() {
        hint!("nothing was changed; without --dry-run it is done");
    }
}

fn said(failures: &[String]) -> ExitCode {
    for failure in failures {
        warn!("{failure}");
    }
    ended(ExitCode::SUCCESS, failures)
}

fn ended(code: ExitCode, failures: &[String]) -> ExitCode {
    if failures.is_empty() {
        code
    } else {
        ExitCode::from(EXIT_FAILURE)
    }
}

fn document(plan: &Plan, is_dry: bool, failures: &[String]) -> serde_json::Value {
    let creates = plan.creates.iter();
    let creates =
        creates.map(|(name, of)| serde_json::json!({ "session": name, "repository": of.id }));
    serde_json::json!({
        "schema_version": 1,
        "operation": "organize",
        "dry_run": is_dry,
        "creates": creates.collect::<Vec<_>>(),
        "moves": plan.moves,
        "renames": plan.renames,
        "stays": plan.stays,
        "failures": failures,
    })
}

/// Take the last run back, the last change first. What can't be is told, and
/// kept for another try.
async fn undo(mut server: Server, session: Option<&str>) -> Done {
    let usage = |message: &str| Refusal::new(codes::USAGE_ERROR, message, "", EXIT_USAGE);
    if session.is_some() {
        return Err(usage(
            "--undo takes the whole last run back, not that of one session",
        ));
    }
    let nothing = |message: &str| Refusal::new(codes::NO_SUCH_TARGET, message, "", EXIT_FAILURE);
    let mut record = Record::load()?.ok_or_else(|| nothing("there is no run to take back"))?;
    if record.host != server.host().await?.host.to_string() {
        return Err(nothing("the last run was on another server"));
    }
    let (mut left, mut failures, mut undone) = (Vec::new(), Vec::new(), 0_usize);
    while let Some(step) = record.steps.pop() {
        match take_back(&mut server, &step).await {
            Ok(was_done) => undone += usize::from(was_done),
            Err(why) if why.is_lost() => {
                record.steps.push(step);
                left.reverse();
                record.steps.extend(left);
                record.save()?;
                return Err(why.into());
            }
            Err(why) => {
                failures.push(why.to_string());
                left.push(step);
            }
        }
    }
    left.reverse();
    record.steps = left;
    record.save()?;
    if undone == 0 && failures.is_empty() {
        return Err(nothing(
            "the server does not know the last run any more; it keeps one for a day",
        ));
    }
    if server.json {
        let code = crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "operation": "organize-undo",
            "undone": undone,
            "failures": failures,
        }));
        return Ok(ended(code, &failures));
    }
    let plural = if undone == 1 { "" } else { "s" };
    outln!("{undone} change{plural} taken back");
    Ok(said(&failures))
}

/// Whether there was something to take back.
async fn take_back(server: &mut Server, step: &Step) -> Result<bool, LinkError> {
    let Some(done) = server.link.became(step.operation).await? else {
        return Ok(false);
    };
    let request = if step.is_new_session {
        let Some(session) = done.session else {
            return Ok(false);
        };
        let session = SessionKey::from_bytes(*session.as_bytes());
        Request::close_if_empty(CloseTarget::Session(session))
    } else {
        Request::undo(phux_core::OperationId::from_bytes(
            *step.operation.as_bytes(),
        ))
    };
    server.link.done(&request).await.map(|_| true)
}
