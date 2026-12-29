//! `phux tag`: the same verbs, flags and JSON as on 1.x.

use std::collections::{BTreeMap, BTreeSet};
use std::process::ExitCode;

use phux_client::blocks::{LinkError, same};
use phux_client::pane_requests::TagAction as Performed;
use phux_client_core::blocks::Request;
use phux_core::SessionKey;
use phux_core::block::{Block, TagName};
use phux_protocol::ids::ResourceId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::words::Target;

use super::aim::read;
use super::change::Thing;
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Server, codes};
use crate::commands::attach::far::from_here;

pub(super) async fn run(mut server: Server, args: crate::commands::TagArgs) -> Done {
    let action = args.action;
    let (target, json, performed, add, remove) = match &action {
        crate::commands::TagAction::Ls { target, json } => {
            (target, json.json, Performed::Ls, None, None)
        }
        crate::commands::TagAction::Add { target, tags, json } => {
            (target, json.json, Performed::Add, Some(names(tags)?), None)
        }
        crate::commands::TagAction::Rm { target, tags, json } => {
            (target, json.json, Performed::Rm, None, Some(names(tags)?))
        }
    };
    let found = set(&mut server, target).await?;
    let add = add.unwrap_or_default();
    let remove = remove.unwrap_or_default();
    if performed != Performed::Ls {
        for one in &found {
            let block = same(&one.block.block).map_err(LinkError::from)?;
            let request = Request::tag(block, add.clone(), remove.clone());
            server.done(&request).await?;
        }
    }
    let rows = read_back(&mut server, &found).await?;
    if json {
        return Ok(crate::output::json(&phux_client::tags::tag_document(
            performed, &rows,
        )));
    }
    print_table(&rows);
    Ok(ExitCode::SUCCESS)
}

/// Every block the words name: a tag's matches, a session's blocks, a tab's,
/// or the one block.
pub(super) async fn set(server: &mut Server, target: &str) -> Result<Vec<wire::Match>, Refusal> {
    if matches!(read(target)?.target, Target::Tag(_)) {
        return server.tagged(target).await;
    }
    let tab = match server.thing(target).await? {
        Thing::Session(_) => None,
        Thing::Tab(tab) => Some(tab),
        Thing::Block(_) => return Ok(vec![server.block(target).await?]),
    };
    let view = server.view()?;
    let held: Option<BTreeSet<_>> = tab.map(|tab| {
        view.tab(tab)
            .map_or_default(|tab| tab.layout.blocks().collect())
    });
    let is_meant = |block: &&Block| held.as_ref().is_none_or(|held| held.contains(&block.key));
    let meant = view.blocks().filter(is_meant);
    let all: Vec<_> = meant
        .map(|block| found(server, block))
        .collect::<Result<_, _>>()?;
    if all.is_empty() {
        let message = format!("there is nothing in `{target}`");
        let code = codes::NO_SUCH_TARGET;
        return Err(Refusal::new(code, message, "", EXIT_FAILURE));
    }
    Ok(all)
}

fn found(server: &Server, block: &Block) -> Result<wire::Match, Refusal> {
    let reference = server.link.block(block.key)?;
    let found = wire::Match {
        block: reference,
        alias: wire::Alias(block.alias.0),
        name: block.name.clone(),
        session: same(&block.session).map_err(LinkError::from)?,
        made_by: same(&block.made_by).map_err(LinkError::from)?,
    };
    Ok(found)
}

/// The tags on each block, read back after an edit.
async fn read_back(
    server: &mut Server,
    found: &[wire::Match],
) -> Result<Vec<(ResourceId, Vec<String>)>, Refusal> {
    let mut by_session: BTreeMap<SessionKey, Vec<wire::BlockView>> = BTreeMap::new();
    let mut rows = Vec::with_capacity(found.len());
    for one in found {
        let session = same(&one.session).map_err(LinkError::from)?;
        if let std::collections::btree_map::Entry::Vacant(vacant) = by_session.entry(session) {
            let blocks = server
                .link
                .blocks_of(same(&one.session).map_err(LinkError::from)?)
                .await?;
            vacant.insert(blocks);
        }
        let tags = by_session.get(&session).and_then(|blocks| {
            let view = blocks.iter().find(|view| view.block.key == one.block.block);
            view.map(|view| view.block.tags.iter().map(ToString::to_string).collect())
        });
        rows.push((from_here(one.alias.0), tags.unwrap_or_default()));
    }
    Ok(rows)
}

fn names(tags: &[String]) -> Result<BTreeSet<TagName>, Refusal> {
    let mut out = BTreeSet::new();
    for raw in tags {
        let Some(text) = phux_client::tags::one(raw) else {
            continue;
        };
        let name = TagName::new(text).map_err(|why| {
            let message = format!("`{raw}` is no tag: {why}");
            Refusal::new(codes::INVALID_SELECTOR, message, "", EXIT_USAGE)
        })?;
        out.insert(name);
    }
    if out.is_empty() {
        return Err(Refusal::new(
            codes::INVALID_SELECTOR,
            "name a tag".to_owned(),
            "",
            EXIT_USAGE,
        ));
    }
    Ok(out)
}

fn print_table(rows: &[(ResourceId, Vec<String>)]) {
    let mut table = crate::human::Table::new(&["PANE", "TAGS"]);
    for (id, tags) in rows {
        table.row([id.to_string(), tags.join(" ")]);
    }
    table.print();
}
