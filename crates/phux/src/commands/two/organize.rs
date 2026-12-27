//! `phux organize` on a 2.0 server: each block in the session of the repository
//! that its folder is in, and back.
//!
//! What a block is does not matter, only its folder. Every change is a request
//! of its own that the server can undo. Their names are written down before the
//! first is sent, so a run that was cut short is taken back too.

use std::collections::HashMap;
use std::process::ExitCode;

use phux_client::blocks::LinkError;
use phux_client_core::blocks::Request;
use phux_client_core::organize::{
    DEFAULT_MIN_CONFIDENCE, Facts, JudgeKind, PaneFacts, Plan, PlanInput, SessionFacts, candidates,
    heuristic_verdicts, plan,
};
use phux_client_runtime::organize::ProjectCache;
use phux_core::block::{BlockKey, CloseTarget, Home, PlaceAt};
use phux_core::{Attrs, Key16 as _, SessionKey, SessionLifetime};
use phux_protocol::ids;
use serde::Serialize;

use super::{Done, EXIT_FAILURE, EXIT_USAGE, LIST, Refusal, Two, codes};
use crate::commands::OrganizeArgs;
use crate::commands::ls::local_hostname;
use crate::human::printable;
use crate::output::quoted;

mod record;

use record::{Record, Step};

/// A block that stays because nobody can say where it belongs.
#[derive(Debug, Serialize)]
struct Stay {
    block: String,
    session: String,
    why: String,
}

/// What is there.
#[derive(Default)]
struct Seen {
    facts: Facts,
    stays: Vec<Stay>,
}

pub(super) async fn run(mut two: Two, args: OrganizeArgs) -> Done {
    if args.undo {
        return undo(two, args.session.as_deref()).await;
    }
    let mut projects = ProjectCache::new(Some(&local_hostname()));
    let mut seen = look(&mut two, &mut projects).await?;
    let name = args.session.as_deref();
    let scope = seen.facts.scope(name).ok_or_else(|| {
        let message = format!("there is no session {}", quoted(name.unwrap_or_default()));
        Refusal::new(codes::NO_SUCH_TARGET, message, LIST, EXIT_USAGE)
    })?;
    seen.stays
        .retain(|stay| name.is_none_or(|name| stay.session == name));
    let Facts { sessions, panes } = &seen.facts;
    let candidates = candidates(sessions, panes, scope);
    let input = PlanInput {
        panes,
        scope,
        candidates: &candidates,
        judge: JudgeKind::Heuristic,
        min_confidence: DEFAULT_MIN_CONFIDENCE,
    };
    let plan = plan(input, &heuristic_verdicts(panes, scope, &candidates));
    if !two.json {
        print(&plan, &seen, args.dry_run);
    }
    let failures = if args.dry_run || plan.is_empty() {
        Vec::new()
    } else {
        carry_out(&mut two, &plan, &mut projects).await?
    };
    if two.json {
        let code = crate::output::json(&document(&plan, &seen, args.dry_run, &failures));
        return Ok(ended(code, &failures));
    }
    Ok(said(&failures))
}

/// Every session of this host, and every block on a screen of it.
async fn look(two: &mut Two, projects: &mut ProjectCache) -> Result<Seen, Refusal> {
    let host = two.host().await?;
    let mut seen = Seen::default();
    for line in host.sessions.iter().filter(|line| line.host == host.host) {
        two.watch(line).await?;
        let view = two.view()?;
        let session = view.session();
        let Some(key) = ids::SessionKey::new(session.key.to_bytes()) else {
            continue;
        };
        let repository = session.attrs.repository.as_deref();
        seen.facts.sessions.push(SessionFacts {
            key,
            name: session.name.clone(),
            intake: line.session.key == host.intake,
            project_id: repository.map(|of| of.id.clone()),
            project_name: repository.map(|of| of.name.clone()),
            checkout: repository.map(|of| of.checkout.clone()),
        });
        // As they are on the screen, so that they have that order afterwards too.
        let shown = view.tabs().flat_map(|tab| tab.layout.blocks());
        // What is bound to another goes where that one goes.
        let blocks = shown.filter_map(|key| view.block(key));
        for block in blocks.filter(|block| block.bound_to.is_none()) {
            let label = format!("@{}", block.alias.0);
            let live = view.live_of(block.key);
            let folder = live.and_then(|live| live.status.as_ref()?.directory.clone());
            let folder = folder.filter(|folder| !folder.is_empty());
            let project = folder.as_deref().and_then(|folder| projects.of(folder));
            let why = match (&block.home, &folder, &project) {
                (Home::Here, Some(_), Some(_)) => None,
                (Home::Here, Some(folder), None) => {
                    Some(format!("{} is in no repository", printable(folder)))
                }
                (Home::Here, None, _) => Some("it has no folder".to_owned()),
                _ => Some("it runs on another computer".to_owned()),
            };
            seen.stays.extend(why.map(|why| Stay {
                block: label.clone(),
                session: session.name.clone(),
                why,
            }));
            let Some(resource) = ids::ResourceKey::new(block.key.to_bytes()) else {
                continue;
            };
            if block.home != Home::Here {
                continue;
            }
            seen.facts.panes.push(PaneFacts {
                key: resource,
                label,
                session: key,
                title: None,
                cwd: folder,
                agent: None,
                status: String::new(),
                project_id: project.as_ref().map(|of| of.id.clone()),
                project_name: project.as_ref().map(|of| of.name.clone()),
                checkout: project.map(|of| of.checkout),
            });
        }
    }
    Ok(seen)
}

/// Do all of it. What the server refuses is told, and the rest is done.
async fn carry_out(
    two: &mut Two,
    plan: &Plan,
    projects: &mut ProjectCache,
) -> Result<Vec<String>, Refusal> {
    let host = two.host().await?.host.to_string();
    let changes = plan.moves.len() + plan.renames.len();
    let steps = std::iter::repeat_with(Step::made).take(plan.creates.len());
    let steps = steps.chain(std::iter::repeat_with(Step::changed).take(changes));
    let record = Record {
        host,
        steps: steps.collect(),
    };
    record.save()?;
    let mut steps = record.steps.iter();
    let mut failures = Vec::new();
    let mut made = HashMap::new();
    for new in &plan.creates {
        let attrs = Attrs {
            directory: Some(new.checkout.clone().into()),
            repository: projects.of(&new.checkout).map(Box::new),
            ..Attrs::default()
        };
        let request =
            Request::create_session(new.name.clone(), SessionLifetime::Persistent, attrs, &[]);
        let what = format!("session {}", quoted(&new.name));
        let done = do_step(two, steps.next(), &request, &what, &mut failures).await?;
        if let Some(session) = done.and_then(|done| done.session) {
            let session = SessionKey::from_bytes(*session.as_bytes());
            made.insert(new.name.as_str(), session);
        }
    }
    for one in &plan.moves {
        let step = steps.next();
        let there = one
            .to
            .map(|key| SessionKey::from_bytes(*key.as_bytes()))
            .or_else(|| made.get(one.to_name.as_str()).copied());
        // It was said already that its session could not be made.
        let Some(session) = there else { continue };
        let at = PlaceAt::NewTab {
            session,
            index: None,
            name: None,
        };
        let request = Request::place(BlockKey::from_bytes(*one.pane.as_bytes()), at);
        do_step(two, step, &request, &one.label, &mut failures).await?;
    }
    for one in &plan.renames {
        let session = SessionKey::from_bytes(*one.session.as_bytes());
        let request = Request::rename_session(session, one.to.clone());
        let what = format!("session {}", quoted(&one.from));
        do_step(two, steps.next(), &request, &what, &mut failures).await?;
    }
    Ok(failures)
}

async fn do_step(
    two: &mut Two,
    step: Option<&Step>,
    request: &Request,
    what: &str,
    failures: &mut Vec<String>,
) -> Result<Option<phux_protocol::v2::Applied>, Refusal> {
    let operation = step.map(|step| step.operation);
    match two.make(operation, request).await {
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

fn print(plan: &Plan, seen: &Seen, is_dry: bool) {
    let folder = |key| {
        let pane = seen.facts.panes.iter().find(|pane| pane.key == key);
        printable(
            pane.and_then(|pane| pane.cwd.as_deref())
                .unwrap_or_default(),
        )
    };
    if plan.is_empty() {
        outln!("Nothing to move: every block is where it belongs.");
    }
    for new in &plan.creates {
        let (name, of) = (printable(&new.name), printable(&new.checkout));
        outln!("new session {name}, for {of}");
    }
    for one in &plan.moves {
        let (from, to) = (printable(&one.from_name), printable(&one.to_name));
        let folder = folder(one.pane);
        outln!("{}  {from} -> {to}, as it is in {folder}", one.label);
    }
    for one in &plan.renames {
        let (from, to) = (printable(&one.from), printable(&one.to));
        outln!("session {from} -> {to}, as all in it is of that repository");
    }
    for stay in &seen.stays {
        let session = printable(&stay.session);
        outln!("{}  stays in {session}: {}", stay.block, stay.why);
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

fn document(plan: &Plan, seen: &Seen, is_dry: bool, failures: &[String]) -> serde_json::Value {
    let creates = plan
        .creates
        .iter()
        .map(|new| serde_json::json!({ "session": new.name, "repository": new.project_id }));
    let moves = plan.moves.iter().map(
        |one| serde_json::json!({ "block": one.label, "from": one.from_name, "to": one.to_name }),
    );
    let renames = plan
        .renames
        .iter()
        .map(|one| serde_json::json!({ "from": one.from, "to": one.to }));
    serde_json::json!({
        "schema_version": 1,
        "operation": "organize",
        "dry_run": is_dry,
        "creates": creates.collect::<Vec<_>>(),
        "moves": moves.collect::<Vec<_>>(),
        "renames": renames.collect::<Vec<_>>(),
        "stays": seen.stays,
        "failures": failures,
    })
}

/// Take the last run back, the last change first. What can't be is told, and
/// kept for another try.
async fn undo(mut two: Two, session: Option<&str>) -> Done {
    let usage = |message: &str| Refusal::new(codes::USAGE_ERROR, message, "", EXIT_USAGE);
    if session.is_some() {
        return Err(usage(
            "--undo takes the whole last run back, not that of one session",
        ));
    }
    let nothing = |message: &str| Refusal::new(codes::NO_SUCH_TARGET, message, "", EXIT_FAILURE);
    let mut record = Record::load()?.ok_or_else(|| nothing("there is no run to take back"))?;
    if record.host != two.host().await?.host.to_string() {
        return Err(nothing("the last run was on another server"));
    }
    let (mut left, mut failures, mut undone) = (Vec::new(), Vec::new(), 0_usize);
    while let Some(step) = record.steps.pop() {
        match take_back(&mut two, &step).await {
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
    if two.json {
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
async fn take_back(two: &mut Two, step: &Step) -> Result<bool, LinkError> {
    let Some(done) = two.link.became(step.operation).await? else {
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
    two.link.done(&request).await.map(|_| true)
}
