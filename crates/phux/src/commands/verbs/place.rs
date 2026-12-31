//! What moves a block: `mv`, `insert-pane`, `swap-pane` and
//! `slot`.

use std::process::ExitCode;
use std::time::Duration;

use phux_client::blocks::{Link, LinkError, same};
use phux_client_core::blocks::Request;
use phux_core::block::{Block, BlockKey, CloseTarget, HostKey, PlaceAt, Share, Side, Stack};
use phux_core::session::Attrs;
use phux_core::{SessionKey, SessionLifetime};
use phux_protocol::v2::OperationId;
use phux_protocol::v2::words::Target;
use serde_json::{Value, json};

use super::aim::read;
use super::asks::at_of;
use super::open::is_taken;
use super::{
    Done, EXIT_FAILURE, EXIT_UNREACHABLE, EXIT_USAGE, Refusal, Server, codes, no_session, old,
};
use crate::commands::attach::far;
use crate::commands::new::{name_taken, new_session_name};
use crate::commands::{InsertPaneArgs, MvArgs, SlotAction, SlotArgs, SpawnSplit, SwapPaneArgs};

/// Next to a block, divided as the arguments say.
pub(super) fn beside(block: BlockKey, split: SpawnSplit, ratio: f32) -> Result<PlaceAt, Refusal> {
    let side = match split {
        SpawnSplit::Horizontal => Side::Below,
        SpawnSplit::Vertical => Side::Right,
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the arguments take only what is between 0 and 1"
    )]
    let part = (ratio * f32::from(Share::WHOLE)).round() as u16;
    let share = Share::new(part)
        .map_err(|why| Refusal::new(codes::USAGE_ERROR, format!("--ratio: {why}"), "", 2))?;
    Ok(PlaceAt::Beside {
        block,
        side,
        share: Some(share),
    })
}

/// A block, as it was named and as requests name it.
#[derive(Debug, Clone)]
pub(super) struct One {
    pub(super) key: BlockKey,
    pub(super) number: u32,
}

impl Server {
    pub(super) async fn one(&mut self, target: &str) -> Result<One, Refusal> {
        let found = self.block(target).await?;
        Ok(One {
            key: same(&found.block.block).map_err(LinkError::from)?,
            number: found.alias.0,
        })
    }

    /// The stack a block is in.
    async fn stack_of(&mut self, one: &One) -> Result<Stack, Refusal> {
        self.block_in_view(&format!("^{}", one.key)).await?;
        let view = self.view()?;
        let tab = view.tab_of(one.key).and_then(|tab| view.tab(tab));
        let mut stacks = tab.into_iter().flat_map(|tab| tab.layout.leaves());
        let stack = stacks.find(|stack| stack.holds(one.key));
        stack.cloned().ok_or_else(|| on_no_screen(one))
    }

    /// What puts a block in a tab of its own in a session, or with `tab` all of
    /// the tab that it is in.
    async fn join_session(
        &mut self,
        one: &One,
        tab: bool,
        to: SessionKey,
    ) -> Result<Request, Refusal> {
        if !tab {
            let (index, name) = (None, None);
            let at = PlaceAt::NewTab {
                session: to,
                index,
                name,
            };
            return Ok(Request::place(one.key, at));
        }
        self.block_in_view(&format!("^{}", one.key)).await?;
        let tab = self.view()?.tab_of(one.key);
        let tab = tab.ok_or_else(|| on_no_screen(one))?;
        // The server takes a place behind the last one for the end.
        Ok(Request::move_tab(tab, to, u16::MAX))
    }

    /// The block that `there` means on this server, and the server.
    async fn block_to_show(&mut self, there: &str) -> Result<(Block, HostKey), Refusal> {
        let key = self.block_in_view(there).await?;
        let host = self.link.host().await?.host;
        let host = same(&host).map_err(LinkError::from)?;
        let block = self.view()?.block(key).cloned();
        let block = block.ok_or_else(|| {
            let message = format!("{there} is gone from there");
            Refusal::new(codes::NO_SUCH_TARGET, message, "", EXIT_FAILURE)
        })?;
        Ok((block, host))
    }

    /// Show the block `there` of the server `far` on `computer` here as well,
    /// at `at`.
    pub(super) async fn shows(
        &mut self,
        (far, computer): (&mut Self, &str),
        there: &str,
        at: PlaceAt,
        operation: Option<OperationId>,
    ) -> Result<One, Refusal> {
        let found = far.block_to_show(there).await;
        // This verb asks both servers, so only here is it known whose words these are.
        let (block, host) = found.map_err(|why| named_there(why, computer))?;
        let key = block.key;
        let request = Request::show(&block, host, at);
        let made = self.make(operation, &request).await?;
        let number = made.blocks.first().map_or(0, |block| block.alias.0);
        Ok(One { key, number })
    }

    /// Do it, and say so.
    async fn placed(
        &mut self,
        request: &Request,
        operation: &str,
        blocks: &[(&str, &One)],
        summary: &str,
    ) -> Done {
        self.done(request).await?;
        if !self.json {
            outln!("{summary}{}", far::on_there());
            return Ok(ExitCode::SUCCESS);
        }
        Ok(placed_document(operation, blocks))
    }
}

fn placed_document(operation: &str, blocks: &[(&str, &One)]) -> ExitCode {
    crate::output::json(&placed_words(operation, blocks))
}

fn placed_words(operation: &str, blocks: &[(&str, &One)]) -> Value {
    let mut said = json!({ "schema_version": 1, "operation": operation });
    for (name, one) in blocks {
        said[format!("{name}terminal_id")] = one.number.into();
        said[format!("{name}at")] = at_of(one.number).into();
        said[format!("{name}block")] = one.key.to_string().into();
    }
    said
}

pub(super) async fn mv(mut server: Server, args: MvArgs) -> Done {
    let source = server.one(&args.source).await?;
    if args.new_session {
        return to_new(server, &source, args.dest, args.tab).await;
    }
    let dest = args.dest.unwrap_or_default();
    let session = if args.tab {
        Some(server.known_session(&dest).await?)
    } else if let Target::Named(name) = &read(&dest)?.target {
        server.session(name.as_str()).await?
    } else {
        None
    };
    if let Some(session) = session {
        let to = same(&session.session.key).map_err(LinkError::from)?;
        let request = server.join_session(&source, args.tab, to).await?;
        let summary = moved(&source, args.tab, &session.session.name);
        let blocks = [("source_", &source)];
        return server
            .placed(&request, "move-pane", &blocks, &summary)
            .await;
    }
    let target = server.one(&dest).await?;
    let at = beside(target.key, args.split, args.ratio)?;
    let summary = format!("moved @{} beside @{}", source.number, target.number);
    let blocks = [("source_", &source), ("target_", &target)];
    let request = Request::place(source.key, at);
    server
        .placed(&request, "move-pane", &blocks, &summary)
        .await
}

fn moved(source: &One, tab: bool, session: &str) -> String {
    let what = if tab { "the tab of " } else { "" };
    format!("moved {what}@{} to {session}", source.number)
}

/// Move it, or its tab, into a session that is made for it.
async fn to_new(mut server: Server, source: &One, name: Option<String>, tab: bool) -> Done {
    let name = match name {
        Some(name) => name,
        None => new_session_name(&server.session_names().await?),
    };
    let (lifetime, attrs) = (SessionLifetime::Persistent, Attrs::default());
    let create = Request::create_session(name.clone(), lifetime, attrs, &[]);
    let made = match server.link.done(&create).await {
        Err(why) if is_taken(&why) => return Err(name_taken(&name)),
        made => made?,
    };
    let session = made.session.ok_or_else(|| no_session(&name))?;
    let to = same(&session).map_err(LinkError::from)?;
    let done = match server.join_session(source, tab, to).await {
        Ok(request) => server.done(&request).await.map(drop),
        Err(why) => Err(why),
    };
    if let Err(why) = done {
        // Nothing came into it, so it goes again. Why it did not is what counts.
        let empty = Request::close_if_empty(CloseTarget::Session(to));
        let _ = server.link.done(&empty).await;
        return Err(why);
    }
    if server.json {
        let mut said = placed_words("move-pane", &[("source_", source)]);
        said["session"] = name.into();
        return Ok(crate::output::json(&said));
    }
    outln!("{}{}", moved(source, tab, &name), far::on_there());
    Ok(ExitCode::SUCCESS)
}

pub(super) async fn insert(mut server: Server, args: InsertPaneArgs) -> Done {
    let target = server.one(&args.target).await?;
    if let Some((computer, there)) = far::split(&args.new_pane, &server.socket)? {
        return show(server, &args, &target, &computer, &there).await;
    }
    let new = server.one(&args.new_pane).await?;
    let at = beside(target.key, args.split, args.ratio)?;
    let summary = format!("inserted @{} beside @{}", new.number, target.number);
    let blocks = [("target_", &target), ("new_", &new)];
    let request = Request::place(new.key, at);
    server
        .placed(&request, "insert-pane", &blocks, &summary)
        .await
}

/// The server here takes up to 12 s to log in there.
const THERE: Duration = Duration::from_secs(20);

/// The server on a computer that the one of `server` has linked.
pub(super) async fn linked_there(server: &Server, computer: &str) -> Result<Server, Refusal> {
    let link = Link::through(&server.socket, computer, "phux");
    let link = match tokio::time::timeout(THERE, link).await {
        Err(_) => {
            let message = format!("the server on '{computer}' does not answer");
            let (code, remedy) = (codes::TIMEOUT, "run `phux doctor` there");
            return Err(Refusal::new(code, message, remedy, EXIT_UNREACHABLE));
        }
        Ok(Err(LinkError::Old)) => {
            return Err(old::there(Some(computer)));
        }
        Ok(link) => link?,
    };
    Ok(Server {
        link,
        json: server.json,
        socket: server.socket.clone(),
    })
}

/// `why` from the server on `computer`, with its blocks as they are named here.
pub(super) fn named_there(mut why: Refusal, computer: &str) -> Refusal {
    for words in [&mut why.err.message, &mut why.err.remedy] {
        *words = far::with_computer(words, computer);
    }
    why
}

/// Show a block of a linked computer beside `target`. It goes on there.
async fn show(
    mut server: Server,
    args: &InsertPaneArgs,
    target: &One,
    computer: &str,
    there: &str,
) -> Done {
    let mut far = linked_there(&server, computer).await?;
    let at = beside(target.key, args.split, args.ratio)?;
    let new = server.shows((&mut far, computer), there, at, None).await?;
    let summary = format!(
        "{} is shown as @{} beside @{}",
        args.new_pane, new.number, target.number
    );
    if server.json {
        let blocks = [("target_", target), ("new_", &new)];
        return Ok(placed_document("insert-pane", &blocks));
    }
    outln!("{summary}");
    Ok(ExitCode::SUCCESS)
}

pub(super) async fn swap(mut server: Server, args: SwapPaneArgs) -> Done {
    let first = server.one(&args.first).await?;
    let second = server.one(&args.second).await?;
    let summary = format!("swapped @{} and @{}", first.number, second.number);
    let blocks = [("first_", &first), ("second_", &second)];
    let request = Request::swap(first.key, second.key);
    server
        .placed(&request, "swap-pane", &blocks, &summary)
        .await
}

pub(super) async fn slot(mut server: Server, args: SlotArgs) -> Done {
    match args.action {
        SlotAction::Add { pane, to, .. } => {
            let pane = server.one(&pane).await?;
            let to = server.one(&to).await?;
            let request = Request::place(pane.key, PlaceAt::Stack { with: to.key });
            let summary = format!("@{} is stacked with @{}", pane.number, to.number);
            let blocks = [("", &pane), ("slot_", &to)];
            server.placed(&request, "slot-add", &blocks, &summary).await
        }
        SlotAction::Out {
            pane, split, ratio, ..
        } => {
            let pane = server.one(&pane).await?;
            let stack = server.stack_of(&pane).await?;
            let rest = stack.blocks().iter().find(|key| **key != pane.key);
            let rest = rest.ok_or_else(|| alone(&pane))?;
            let request = Request::place(pane.key, beside(*rest, split, ratio)?);
            let summary = format!("@{} has a spot of its own", pane.number);
            server
                .placed(&request, "slot-out", &[("", &pane)], &summary)
                .await
        }
        SlotAction::Next { pane, .. } => step(server, &pane, false, "slot-next").await,
        SlotAction::Prev { pane, .. } => step(server, &pane, true, "slot-prev").await,
    }
}

/// Put the one after or before what is in front there now in front of it.
async fn step(mut server: Server, target: &str, back: bool, operation: &str) -> Done {
    let pane = server.one(target).await?;
    let stack = server.stack_of(&pane).await?;
    let blocks = stack.blocks();
    if blocks.len() < 2 {
        return Err(alone(&pane));
    }
    let ahead = if back { blocks.len() - 1 } else { 1 };
    let front = stack.default_front();
    let at = blocks.iter().position(|key| *key == front);
    let next = (at.unwrap_or_default() + ahead) % blocks.len();
    let request = Request::bring_forward(blocks[next]);
    let summary = format!("another one is in front in the stack of @{}", pane.number);
    server
        .placed(&request, operation, &[("", &pane)], &summary)
        .await
}

fn on_no_screen(one: &One) -> Refusal {
    let message = format!("@{} is on no screen", one.number);
    let remedy = "`phux mv --help` says how to put it somewhere";
    Refusal::new(codes::CLI_ERROR, message, remedy, EXIT_USAGE)
}

fn alone(one: &One) -> Refusal {
    let message = format!("@{} is in no stack with others", one.number);
    let remedy = "`phux slot add --help` says how to stack one behind another";
    Refusal::new(codes::CLI_ERROR, message, remedy, EXIT_USAGE)
}
