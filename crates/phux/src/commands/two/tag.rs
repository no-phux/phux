//! `phux tag` on a 2.0 server: the same verbs, flags and JSON as on 1.x.

use std::collections::{BTreeMap, BTreeSet};
use std::process::ExitCode;

use phux_client::blocks::{LinkError, same};
use phux_client::pane_requests::TagAction as Performed;
use phux_client_core::blocks::Request;
use phux_core::SessionKey;
use phux_core::block::{BlockKey, TagName};
use phux_protocol::ids::ResourceId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::words::Target;

use super::aim::read;
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Two, codes};

pub(super) async fn run(mut two: Two, args: crate::commands::TagArgs) -> Done {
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
    let found = set(&mut two, target).await?;
    let add = add.unwrap_or_default();
    let remove = remove.unwrap_or_default();
    if performed != Performed::Ls {
        for one in &found {
            let block = same(&one.block.block).map_err(LinkError::from)?;
            let request = Request::tag(block, add.clone(), remove.clone());
            two.link.done(&request).await?;
        }
    }
    let rows = read_back(&mut two, &found).await?;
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
async fn set(two: &mut Two, target: &str) -> Result<Vec<wire::Match>, Refusal> {
    let said = read(target)?;
    match &said.target {
        Target::Tag(_) => two.tagged(target).await,
        Target::Named(name) => {
            if let Some(session) = two.session(name.as_str()).await? {
                return in_session(two, &session).await;
            }
            Ok(vec![two.block(target).await?])
        }
        Target::Tab(session, tab) => {
            let session = two.known_session(session.as_str()).await?;
            let tab_key = two.tab_called(&session, tab.as_str()).await?;
            let all = in_session(two, &session).await?;
            let view = two.view()?;
            let held: Vec<_> = view
                .tab(tab_key)
                .map_or_default(|tab| tab.layout.blocks().collect());
            let in_tab = |one: &wire::Match| {
                let key = BlockKey::from_bytes(*one.block.block.as_bytes());
                held.contains(&key)
            };
            let found: Vec<_> = all.into_iter().filter(in_tab).collect();
            if found.is_empty() {
                let message = format!("there is nothing in `{target}`");
                return Err(Refusal::new(
                    codes::NO_SUCH_TARGET,
                    message,
                    "",
                    EXIT_FAILURE,
                ));
            }
            Ok(found)
        }
        _ => Ok(vec![two.block(target).await?]),
    }
}

async fn in_session(
    two: &mut Two,
    session: &super::aim::SessionLine,
) -> Result<Vec<wire::Match>, Refusal> {
    two.watch(session).await?;
    let blocks: Vec<_> = two.view()?.blocks().cloned().collect();
    let mut all = Vec::new();
    for block in &blocks {
        all.push(found(two, block)?);
    }
    if all.is_empty() {
        let message = format!("there is nothing in `{}`", session.session.name);
        return Err(Refusal::new(
            codes::NO_SUCH_TARGET,
            message,
            "",
            EXIT_FAILURE,
        ));
    }
    Ok(all)
}

fn found(two: &Two, block: &phux_core::block::Block) -> Result<wire::Match, Refusal> {
    let reference = two.link.block(block.key)?;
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
    two: &mut Two,
    found: &[wire::Match],
) -> Result<Vec<(ResourceId, Vec<String>)>, Refusal> {
    let mut by_session: BTreeMap<SessionKey, Vec<wire::BlockView>> = BTreeMap::new();
    let mut rows = Vec::with_capacity(found.len());
    for one in found {
        let session = same(&one.session).map_err(LinkError::from)?;
        if let std::collections::btree_map::Entry::Vacant(vacant) = by_session.entry(session) {
            let blocks = two
                .link
                .blocks_of(same(&one.session).map_err(LinkError::from)?)
                .await?;
            vacant.insert(blocks);
        }
        let tags = by_session.get(&session).and_then(|blocks| {
            let view = blocks.iter().find(|view| view.block.key == one.block.block);
            view.map(|view| view.block.tags.iter().map(ToString::to_string).collect())
        });
        rows.push((ResourceId::local(one.alias.0), tags.unwrap_or_default()));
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
        table.row([crate::commands::attach::far::address(id), tags.join(" ")]);
    }
    table.print();
}
