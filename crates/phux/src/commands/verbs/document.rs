//! `phux agent page|tree|surface` and `phux spawn --app --browser` on the server.
//!
//! What acts in a page here acts in any block whose creator declares methods
//! of these names. Only opening one names its creator.

use std::process::ExitCode;
use std::time::Duration;

use phux_client::blocks::{COPY, LOOK, LinkError, TREE};
use phux_client::tree::element::{ClickError, Clicked, elements, find};
use phux_client::tree::replies::{DocumentSentDocument, ElementClickedDocument};
use phux_client::tree::{Document, DocumentInput, Kind};
use phux_protocol::wire::frame::ErrorCode;
use phux_protocol::{ResourceId, v2 as wire};

use super::{
    Done, EXIT_FAILURE, Refusal, Server, codes, no_agent_command, no_page_mirror, no_tree_command,
};
use crate::commands::agent::AgentAction;
use crate::commands::agent::tree::{
    AppAction, PageAction, SurfaceAction, TreeAction, print_document,
};
use crate::commands::duration::DurationArg;
use crate::commands::json_err::CliError;
use crate::exit_codes::EXIT_WAIT_TIMEOUT;

/// How often a tree that is waited for is read.
const LOOKS_EVERY: Duration = Duration::from_millis(200);

/// The verbs of `phux agent` that are about what is in a picture.
pub(super) async fn agent(server: Server, action: AgentAction) -> Done {
    match action {
        AgentAction::Page { action } => page(server, action).await,
        AgentAction::Tree { action } => tree(server, action).await,
        AgentAction::Surface {
            action: SurfaceAction::Snapshot { target, out, .. },
        } => {
            let picture = two_reads(server, &target, LOOK).await?;
            let (json, picture) = picture;
            Ok(print_document(
                Kind::Surface,
                json,
                out.as_deref(),
                &picture,
            ))
        }
        AgentAction::App {
            action:
                AppAction::Run {
                    name,
                    browser,
                    dry_run: false,
                    pane,
                    args,
                    ..
                },
        } => super::open::program(server, pane.as_deref(), (name, browser), args).await,
        other => Err(no_agent_command(&other)),
    }
}

async fn page(server: Server, action: PageAction) -> Done {
    let (target, input) = match action {
        PageAction::Navigate { target, url, .. } => (target, DocumentInput::Navigate { url }),
        PageAction::Click { target, x, y, .. } => (target, DocumentInput::Click { x, y }),
        PageAction::Drag {
            target,
            x1,
            y1,
            x2,
            y2,
            ..
        } => {
            let (from, to) = ((x1, y1), (x2, y2));
            (target, DocumentInput::Drag { from, to })
        }
        PageAction::Type { target, text, .. } => (target, DocumentInput::Type { text }),
        PageAction::Key { target, key, .. } => return press(server, &target, &key).await,
        PageAction::Scroll { target, dx, dy, .. } => (target, DocumentInput::Scroll { dx, dy }),
        PageAction::Paste { target, text, .. } => {
            (target, DocumentInput::Paste { text, chord: true })
        }
        PageAction::Copy { target, .. } => return copy(server, &target).await,
        PageAction::Mirror(_) => return Err(no_page_mirror()),
    };
    acts(server, &target, &input).await
}

async fn acts(mut server: Server, target: &str, input: &DocumentInput) -> Done {
    let found = server.block(target).await?;
    server.link.act_in(found.block, input).await?;
    Ok(sent(&server, found.alias.0))
}

/// Whoever makes the block knows which keys there are.
async fn press(mut server: Server, target: &str, key: &str) -> Done {
    let found = server.block(target).await?;
    let args = serde_json::json!({"key": key}).to_string().into_bytes();
    let args = phux_protocol::v2::Opaque::new("application/json", args);
    server
        .link
        .call_block(found.block, "key", args, false)
        .await?;
    Ok(sent(&server, found.alias.0))
}

fn sent(server: &Server, alias: u32) -> ExitCode {
    if server.json {
        let sent = DocumentSentDocument::new(&ResourceId::local(alias));
        return crate::output::json(&sent);
    }
    ExitCode::SUCCESS
}

async fn copy(server: Server, target: &str) -> Done {
    let (json, copied) = two_reads(server, target, COPY).await?;
    let copied: serde_json::Value = serde_json::from_slice(&copied.bytes).unwrap_or_default();
    let text = copied["text"].as_str().unwrap_or_default();
    if json {
        let copied = serde_json::json!({"schema_version": 1, "text": text});
        return Ok(crate::output::json(&copied));
    }
    outln!("{text}");
    Ok(ExitCode::SUCCESS)
}

async fn tree(mut server: Server, action: TreeAction) -> Done {
    match action {
        TreeAction::Snapshot { target, .. } => {
            let (json, tree) = two_reads(server, &target, TREE).await?;
            Ok(print_document(Kind::Tree, json, None, &tree))
        }
        TreeAction::Follow {
            target,
            until: Some(until),
            timeout,
            ..
        } => {
            let lasts = timeout.map_or(Duration::MAX, DurationArg::get);
            let (json, tree) = has(server, &target, &until, lasts).await?;
            Ok(print_document(Kind::Tree, json, None, &tree))
        }
        TreeAction::Click { args } if args.is_only_a_click() => {
            let found = server.block(&args.target).await?;
            let tree = server.link.read_named(found.block, TREE).await?;
            let tree = serde_json::from_slice(&tree.bytes).unwrap_or_default();
            let element = find(&elements(&tree), args.selector()?);
            let element = element.map_err(|why| {
                let remedy = "`phux agent tree snapshot TARGET` shows what there is";
                Refusal::new(
                    codes::NO_SUCH_TARGET,
                    ClickError::Find(why).to_string(),
                    remedy,
                    EXIT_FAILURE,
                )
            })?;
            let node = element.id.clone();
            server
                .link
                .act_in(found.block, &DocumentInput::Activate { node })
                .await?;
            let clicked = ElementClickedDocument::new(element, &Clicked::Semantic);
            if server.json {
                return Ok(crate::output::json(&clicked));
            }
            let name = crate::output::quoted(&clicked.name);
            outln!("clicked [{}] {} {name}", clicked.node, clicked.role);
            Ok(ExitCode::SUCCESS)
        }
        other => Err(no_tree_command(&other)),
    }
}

/// Why the tree of `block` cannot be read. One that never had a tree, or whose
/// program is away, is still there: that is said as the server says it.
async fn no_tree(
    server: &mut Server,
    target: &str,
    block: wire::BlockRef,
    why: LinkError,
) -> Refusal {
    let missing = matches!(&why, LinkError::Refused(failed) if failed.code == ErrorCode::NotFound);
    if !missing {
        return why.into();
    }
    match server.block(target).await {
        Ok(now) if now.block != block => closed(),
        Err(none) if none.err.code == codes::NO_SUCH_TARGET => closed(),
        _ => why.into(),
    }
}

/// Whoever waited reads `closed` as an answer, as it is one.
fn closed() -> Refusal {
    let why = "the tree closed before a document matched";
    let error = CliError::new(codes::NO_SUCH_TARGET, why, "").with_cause_code("closed");
    Refusal::from_error(error, EXIT_FAILURE)
}

/// Its tree as soon as `text` is in it. A tree is made only for who asks.
async fn has(
    mut server: Server,
    target: &str,
    text: &str,
    lasts: Duration,
) -> Result<(bool, Document), Refusal> {
    let block = server.block(target).await?.block;
    let looks = async {
        loop {
            let tree = match server.link.read_named(block, TREE).await {
                Ok(tree) => tree,
                Err(why) => return Err(no_tree(&mut server, target, block, why).await),
            };
            if String::from_utf8_lossy(&tree.bytes).contains(text) {
                return Ok::<_, Refusal>(document(&tree));
            }
            tokio::time::sleep(LOOKS_EVERY).await;
        }
    };
    let found = tokio::time::timeout(lasts, looks).await;
    let late = |_| {
        let why = format!("no document matched within {}s", lasts.as_secs());
        let remedy = "raise `--timeout` or loosen `--until`";
        Refusal::new(codes::TIMED_OUT, why, remedy, EXIT_WAIT_TIMEOUT)
    };
    Ok((server.json, found.map_err(late)??))
}

/// What a block answers now, as the document that 1.x prints, and whether to
/// print it as JSON.
async fn two_reads(
    mut server: Server,
    target: &str,
    name: &str,
) -> Result<(bool, Document), Refusal> {
    let found = server.block(target).await?;
    let read = server.link.read_named(found.block, name).await?;
    Ok((server.json, document(&read)))
}

fn document(read: &wire::Opaque) -> Document {
    Document {
        // It is made for this question, so there is no other of it.
        seq: 1,
        bytes: read.bytes.to_vec(),
        content_type: None,
    }
}
