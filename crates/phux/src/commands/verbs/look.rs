//! `phux seen`: how far a person has looked, which the server
//! counts as now when the time is later. And `phux unseen`, to come back later.

use std::process::ExitCode;

use phux_client::blocks::LinkError;
use phux_core::block::BlockKey;
use phux_protocol::v2 as wire;
use phux_protocol::v2::host::unseen::{Asked, MARK};
use phux_protocol::wire::frame::ErrorCode;
use serde_json::json;

use super::asks::{at_of, gone};
use super::change::Thing;
use super::{Done, EXIT_FAILURE, Refusal, Server, codes};
use crate::commands::update::handoff::command_at;
use crate::commands::{SeenArgs, UnseenArgs};

/// `phux seen`: the person has looked, as far as now.
pub(super) async fn seen(mut server: Server, args: SeenArgs) -> Done {
    let keys = marked(&mut server, &args.target).await?;
    let mut blocks = Vec::with_capacity(keys.len());
    for key in &keys {
        let block = server.link.block(*key)?;
        blocks.push(wire::LookedAt {
            block,
            up_to: wire::Stamp(u64::MAX),
        });
    }
    let request_id = server.link.number();
    server
        .link
        .send(wire::client::Seen {
            request_id,
            caller: None,
            looked: Box::new(wire::Looked { blocks }),
            asked_by: None,
        })
        .await?;
    server.link.finished(request_id).await?;
    said(&server, &keys)
}

/// `phux unseen`: the person wants to come back to it.
pub(super) async fn unseen(mut server: Server, args: UnseenArgs) -> Done {
    let keys = marked(&mut server, &args.target).await?;
    let blocks = keys
        .iter()
        .map(|key| wire::BlockKey::from_bytes(*key.as_bytes()));
    let asked = json!(Asked {
        blocks: blocks.collect()
    });
    match server.link.call_host(MARK, &asked).await {
        Err(LinkError::Refused(no)) if no.code == ErrorCode::NotFound => {
            let version = server.link.version();
            return Err(Refusal::new(
                codes::UNSUPPORTED_SERVER,
                format!("the server runs an older phux ({version}), which marks nothing as unread"),
                format!("`{}` takes it along", command_at(&server.socket)),
                EXIT_FAILURE,
            ));
        }
        done => done?,
    };
    said(&server, &keys)
}

fn said(server: &Server, keys: &[BlockKey]) -> Done {
    let names = keys
        .iter()
        .map(|key| Ok(at_of(block_alias(server, *key)?)))
        .collect::<Result<Vec<_>, Refusal>>()?;
    if !server.json {
        return Ok(ExitCode::SUCCESS);
    }
    Ok(crate::output::json(&json!({
        "schema_version": 1,
        "terminals": names,
    })))
}

async fn marked(server: &mut Server, target: &str) -> Result<Vec<BlockKey>, Refusal> {
    let thing = server.thing(target).await?;
    let view = server.view()?;
    let keys = match thing {
        Thing::Block(key) => vec![key],
        Thing::Session(_) => view.blocks().map(|block| block.key).collect(),
        Thing::Tab(tab) => {
            let Some(tab) = view.tab(tab) else {
                return Err(gone());
            };
            tab.layout
                .leaves()
                .into_iter()
                .flat_map(|stack| stack.blocks().to_vec())
                .collect()
        }
    };
    if keys.is_empty() {
        return Err(gone());
    }
    Ok(keys)
}

fn block_alias(server: &Server, key: BlockKey) -> Result<u32, Refusal> {
    server
        .view()?
        .block(key)
        .map(|block| block.alias.0)
        .ok_or_else(gone)
}
