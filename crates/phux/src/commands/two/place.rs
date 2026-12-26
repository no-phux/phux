//! What moves a block, on a 2.0 server: `mv`, `insert-pane`, `swap-pane` and
//! `slot`.

use std::process::ExitCode;
use std::time::Duration;

use phux_client::blocks::{Link, LinkError, same};
use phux_client_core::blocks::Request;
use phux_core::block::{BlockKey, PlaceAt, Share, Side, Stack};
use phux_protocol::v2::words::Target;
use phux_protocol::wire::frame::ErrorCode;
use serde_json::json;

use super::aim::read;
use super::{Done, EXIT_FAILURE, EXIT_UNREACHABLE, EXIT_USAGE, Refusal, Two, codes, old};
use crate::commands::attach::far;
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

impl Two {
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
        said[format!("{name}block")] = one.key.to_string().into();
    }
    crate::output::json(&said)
}

pub(super) async fn mv(mut two: Two, args: MvArgs) -> Done {
    let source = two.one(&args.source).await?;
    if let Target::Named(name) = &read(&args.dest)?.target
        && let Some(session) = two.session(name.as_str()).await?
    {
        let at = PlaceAt::NewTab {
            session: same(&session.session.key).map_err(LinkError::from)?,
            index: None,
            name: None,
        };
        let summary = format!("moved @{} to {}", source.number, session.session.name);
        let request = Request::place(source.key, at);
        let blocks = [("source_", &source)];
        return two.placed(&request, "move-pane", &blocks, &summary).await;
    }
    let target = two.one(&args.dest).await?;
    let at = beside(target.key, args.split, args.ratio)?;
    let summary = format!("moved @{} beside @{}", source.number, target.number);
    let blocks = [("source_", &source), ("target_", &target)];
    let request = Request::place(source.key, at);
    two.placed(&request, "move-pane", &blocks, &summary).await
}

pub(super) async fn insert(mut two: Two, args: InsertPaneArgs) -> Done {
    let target = two.one(&args.target).await?;
    if let Some((computer, there)) = far::split(&args.new_pane, &two.socket)? {
        return show(two, &args, &target, &computer, &there).await;
    }
    let new = two.one(&args.new_pane).await?;
    let at = beside(target.key, args.split, args.ratio)?;
    let summary = format!("inserted @{} beside @{}", new.number, target.number);
    let blocks = [("target_", &target), ("new_", &new)];
    let request = Request::place(new.key, at);
    two.placed(&request, "insert-pane", &blocks, &summary).await
}

/// The server here takes up to 12 s to log in there.
const THERE: Duration = Duration::from_secs(20);

/// The server on a computer that the one of `two` has linked.
pub(super) async fn linked_there(two: &Two, computer: &str) -> Result<Two, Refusal> {
    let link = Link::through(&two.socket, computer, "phux");
    let link = match tokio::time::timeout(THERE, link).await {
        Err(_) => {
            let message = format!("the server on '{computer}' does not answer");
            let (code, remedy) = (codes::TIMEOUT, "run `phux doctor` there");
            return Err(Refusal::new(code, message, remedy, EXIT_UNREACHABLE));
        }
        Ok(Err(LinkError::Refused(no))) if no.code == ErrorCode::VersionIncompatible => {
            return Err(old::there(Some(computer)));
        }
        Ok(link) => link?,
    };
    Ok(Two {
        link,
        json: two.json,
        socket: two.socket.clone(),
    })
}

/// Show a block of a linked computer beside `target`. It goes on there.
async fn show(
    mut two: Two,
    args: &InsertPaneArgs,
    target: &One,
    computer: &str,
    there: &str,
) -> Done {
    let mut far = linked_there(&two, computer).await?;
    let key = far.block_in_view(there).await?;
    let host = far.link.host().await?.host;
    let host = same(&host).map_err(LinkError::from)?;
    let block = far.view()?.block(key).cloned();
    let block = block.ok_or_else(|| {
        let message = format!("{} is gone", args.new_pane);
        Refusal::new(codes::NO_SUCH_TARGET, message, "", EXIT_FAILURE)
    })?;
    let at = beside(target.key, args.split, args.ratio)?;
    let made = two.link.done(&Request::show(&block, host, at)).await?;
    let number = made.blocks.first().map_or(0, |block| block.alias.0);
    let new = One { key, number };
    let summary = format!(
        "{} is shown as @{number} beside @{}",
        args.new_pane, target.number
    );
    if two.json {
        let blocks = [("target_", target), ("new_", &new)];
        return Ok(placed_document("insert-pane", &blocks));
    }
    outln!("{summary}");
    Ok(ExitCode::SUCCESS)
}

pub(super) async fn swap(mut two: Two, args: SwapPaneArgs) -> Done {
    let first = two.one(&args.first).await?;
    let second = two.one(&args.second).await?;
    let summary = format!("swapped @{} and @{}", first.number, second.number);
    let blocks = [("first_", &first), ("second_", &second)];
    let request = Request::swap(first.key, second.key);
    two.placed(&request, "swap-pane", &blocks, &summary).await
}

pub(super) async fn slot(mut two: Two, args: SlotArgs) -> Done {
    match args.action {
        SlotAction::Add { pane, to, .. } => {
            let pane = two.one(&pane).await?;
            let to = two.one(&to).await?;
            let request = Request::place(pane.key, PlaceAt::Stack { with: to.key });
            let summary = format!("@{} is stacked with @{}", pane.number, to.number);
            let blocks = [("", &pane), ("slot_", &to)];
            two.placed(&request, "slot-add", &blocks, &summary).await
        }
        SlotAction::Out {
            pane, split, ratio, ..
        } => {
            let pane = two.one(&pane).await?;
            let stack = two.stack_of(&pane).await?;
            let rest = stack.blocks().iter().find(|key| **key != pane.key);
            let rest = rest.ok_or_else(|| alone(&pane))?;
            let request = Request::place(pane.key, beside(*rest, split, ratio)?);
            let summary = format!("@{} has a spot of its own", pane.number);
            two.placed(&request, "slot-out", &[("", &pane)], &summary)
                .await
        }
        SlotAction::Next { pane, .. } => step(two, &pane, false, "slot-next").await,
        SlotAction::Prev { pane, .. } => step(two, &pane, true, "slot-prev").await,
    }
}

/// Put the one after or before what is in front there now in front of it.
async fn step(mut two: Two, target: &str, back: bool, operation: &str) -> Done {
    let pane = two.one(target).await?;
    let stack = two.stack_of(&pane).await?;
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
    two.placed(&request, operation, &[("", &pane)], &summary)
        .await
}

fn alone(one: &One) -> Refusal {
    let message = format!("@{} is in no stack with others", one.number);
    let remedy = "`phux slot add --help` says how to stack one behind another";
    Refusal::new(codes::CLI_ERROR, message, remedy, EXIT_USAGE)
}
