//! `phux seen`: how far a person has looked, which the server
//! counts as now when the time is later.

use std::process::ExitCode;

use phux_protocol::v2 as wire;
use serde_json::json;

use super::asks::{at_of, gone};
use super::change::Thing;
use super::{Done, Refusal, Server};
use crate::commands::SeenArgs;

/// `phux seen`: the person has looked, as far as now.
pub(super) async fn seen(mut server: Server, args: SeenArgs) -> Done {
    let keys = marked(&mut server, &args.target).await?;
    let mut blocks = Vec::with_capacity(keys.len());
    let mut names = Vec::with_capacity(keys.len());
    for key in keys {
        let block = server.link.block(key)?;
        names.push(at_of(block_alias(&server, key)?));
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
    if !server.json {
        return Ok(ExitCode::SUCCESS);
    }
    Ok(crate::output::json(&json!({
        "schema_version": 1,
        "terminals": names,
    })))
}

async fn marked(
    server: &mut Server,
    target: &str,
) -> Result<Vec<phux_core::block::BlockKey>, Refusal> {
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

fn block_alias(server: &Server, key: phux_core::block::BlockKey) -> Result<u32, Refusal> {
    server
        .view()?
        .block(key)
        .map(|block| block.alias.0)
        .ok_or_else(gone)
}
