//! What moves a block: `mv`, `insert-pane`, `swap-pane` and
//! `slot`.

use std::process::ExitCode;
use std::time::Duration;

use phux_client::blocks::{Link, LinkError, same};
use phux_client_core::blocks::Request;
use phux_core::block::{BlockKey, PlaceAt, Share, Side, Stack};
use phux_protocol::v2::words::Target;
use serde_json::json;

use super::aim::read;
use super::asks::at_of;
use super::{Done, EXIT_FAILURE, EXIT_UNREACHABLE, EXIT_USAGE, Refusal, Server, codes, old};
use crate::commands::attach::far;
use crate::commands::link_error::with_computer;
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
struct One {
    key: BlockKey,
    number: u32,
}

impl Server {
    async fn one(&mut self, target: &str) -> Result<One, Refusal> {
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
        stack.cloned().ok_or_else(|| {
            let message = format!("@{} is on no screen", one.number);
            let remedy = "`phux mv --help` says how to put it somewhere";
            Refusal::new(codes::CLI_ERROR, message, remedy, EXIT_USAGE)
        })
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
    let mut said = json!({ "schema_version": 1, "operation": operation });
    for (name, one) in blocks {
        said[format!("{name}terminal_id")] = one.number.into();
        said[format!("{name}at")] = at_of(one.number).into();
        said[format!("{name}block")] = one.key.to_string().into();
    }
    crate::output::json(&said)
}

pub(super) async fn mv(mut server: Server, args: MvArgs) -> Done {
    let source = server.one(&args.source).await?;
    if let Target::Named(name) = &read(&args.dest)?.target
        && let Some(session) = server.session(name.as_str()).await?
    {
        let at = PlaceAt::NewTab {
            session: same(&session.session.key).map_err(LinkError::from)?,
            index: None,
            name: None,
        };
        let summary = format!("moved @{} to {}", source.number, session.session.name);
        let request = Request::place(source.key, at);
        let blocks = [("source_", &source)];
        return server
            .placed(&request, "move-pane", &blocks, &summary)
            .await;
    }
    let target = server.one(&args.dest).await?;
    let at = beside(target.key, args.split, args.ratio)?;
    let summary = format!("moved @{} beside @{}", source.number, target.number);
    let blocks = [("source_", &source), ("target_", &target)];
    let request = Request::place(source.key, at);
    server
        .placed(&request, "move-pane", &blocks, &summary)
        .await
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
        waits: false,
    })
}

/// `why` from the server on `computer`, with its blocks as they are named here.
fn named_there(mut why: Refusal, computer: &str) -> Refusal {
    for words in [&mut why.err.message, &mut why.err.remedy] {
        *words = with_computer(words, computer);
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
    let key = far.block_in_view(there).await;
    // This verb asks both servers, so only here is it known whose words these are.
    let key = key.map_err(|why| named_there(why, computer))?;
    let host = far.link.host().await?.host;
    let host = same(&host).map_err(LinkError::from)?;
    let block = far.view()?.block(key).cloned();
    let block = block.ok_or_else(|| {
        let message = format!("{} is gone", args.new_pane);
        Refusal::new(codes::NO_SUCH_TARGET, message, "", EXIT_FAILURE)
    })?;
    let at = beside(target.key, args.split, args.ratio)?;
    let made = server.link.done(&Request::show(&block, host, at)).await?;
    let number = made.blocks.first().map_or(0, |block| block.alias.0);
    let new = One { key, number };
    let summary = format!(
        "{} is shown as @{number} beside @{}",
        args.new_pane, target.number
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

fn alone(one: &One) -> Refusal {
    let message = format!("@{} is in no stack with others", one.number);
    let remedy = "`phux slot add --help` says how to stack one behind another";
    Refusal::new(codes::CLI_ERROR, message, remedy, EXIT_USAGE)
}
