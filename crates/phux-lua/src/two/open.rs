//! What opens blocks: `session.create`, `session.new_window`,
//! `session.new_split` and `session.new_block`. A whole window comes in one
//! request, so it is there with all its blocks or not at all.

use std::path::PathBuf;

use phux_client::blocks::terminal;
use phux_client_core::blocks::{OpenStack, OpenTab, Opening, Request};
use phux_core::block::{Axis, FlavorRef, LayoutNode, Opaque, PlaceAt, Share, Why};
use phux_core::resource::TerminalLaunch;
use phux_core::session::Attrs;
use phux_core::{SessionKey, SessionLifetime};
use phux_protocol::v2 as wire;
use serde_json::{Map, Value, json};

use super::change::{Side, key_of, revision, written};
use super::ids;
use super::line::{Line, Which, core, internal, refused, sessions};
use crate::host::{ApiError, Args};
use crate::rex::args;
use crate::rex::launch::{self, Launch};
use crate::rex::terminal::makes;

/// A block to make.
#[derive(Debug, Clone, PartialEq, Eq)]
struct New {
    opening: Opening,
    /// Typed into it once it is there.
    initial_input: Option<String>,
}

/// A window to make: what it is called, and what is in it.
type Window = (OpenTab, LayoutNode<New>);

pub(super) async fn create_session(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    let windows = initial_windows(args)?;
    let name = match args::optional(args, "label")? {
        Some(label) => label.to_owned(),
        None => free_name(line).await?,
    };
    let tabs: Vec<_> = windows.iter().map(|(tab, _)| tab.clone()).collect();
    let create =
        Request::create_session(name, SessionLifetime::Persistent, Attrs::default(), &tabs);
    let applied = line.apply(&create).await?;
    let session = core(&applied.session.ok_or_else(nothing_made)?)?;
    let news: Vec<_> = windows.iter().flat_map(|(_, spec)| spec.leaves()).collect();
    line.type_first(&applied.blocks, &news).await?;
    if windows.is_empty() {
        return Ok(json!({ "session_id": ids::session(session) }));
    }
    let mut blocks = applied.blocks.as_slice();
    let mut made = Vec::new();
    for ((_, spec), tab) in windows.iter().zip(&applied.tabs) {
        let count = spec.leaves().len().min(blocks.len());
        let (here, rest) = blocks.split_at(count);
        made.push(window(&applied, session, *tab, here));
        blocks = rest;
    }
    Ok(json!({ "session_id": ids::session(session), "initial_windows": made }))
}

/// The first `lua-N` that no session is called.
async fn free_name(line: &mut Line) -> Result<String, ApiError> {
    let host = line.host().await?;
    let mut names = (1_u32..).map(|n| format!("lua-{n}"));
    let free = names.find(|name| sessions(&host).all(|session| session.name != *name));
    Ok(free.unwrap_or_default())
}

pub(super) async fn new_window(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    let session = line.watch(Which::of(args)?).await?;
    let (tab, spec) = window_to_make(args)?;
    let applied = line.apply(&Request::open_tab(session, None, &tab)).await?;
    line.type_first(&applied.blocks, &spec.leaves()).await?;
    let tab = applied.tabs.first().ok_or_else(nothing_made)?;
    Ok(window(&applied, session, *tab, &applied.blocks))
}

/// A block in no window.
pub(super) async fn new_block(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    let session = line.watch(Which::of(args)?).await?;
    let new = block_to_make(args)?;
    let why = Why::NotPlaced;
    let (made, applied) = line.open(&new, PlaceAt::Detached { session, why }).await?;
    Ok(json!({
        "block_id": id_of(&made),
        "revision": revision(&applied, session),
    }))
}

/// A layout beside a block. The server takes several blocks at once only as a
/// window of their own, so this one is made block by block.
pub(super) async fn new_split(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    let session = line.watch(Which::of(args)?).await?;
    let spec = spec(args)?;
    let side = Side::parse(args)?;
    let anchor = match args::optional(args, "anchor_id")? {
        Some(id) if id.starts_with("split:") => {
            return Err(ApiError::unsupported("anchoring a new split on a split"));
        }
        Some(id) => line.block(id)?,
        None => line.focused(args::optional(args, "window_id")?)?,
    };
    let (first, _) = line.open(first_of(&spec)?, side.of(anchor)).await?;
    let mut blocks = Vec::new();
    let mut borders = vec![(anchor, key_of(&first))];
    // The first sides ahead of the second ones: layout order.
    let mut work = vec![(&spec, first)];
    while let Some((node, leaf)) = work.pop() {
        let split = match node {
            LayoutNode::Leaf(_) => {
                blocks.push(id_of(&leaf));
                continue;
            }
            LayoutNode::Split(split) => split,
        };
        let beside = Side::after(split.axis, split.share).of(key_of(&leaf));
        let (new, _) = line.open(first_of(&split.second)?, beside).await?;
        borders.push((key_of(&leaf), key_of(&new)));
        work.push((&split.second, new));
        work.push((&split.first, leaf));
    }
    line.watch_key(session).await?;
    let whole = line.whole()?;
    let splits = borders.iter().map(|(a, b)| Some(whole.between(*a, *b)?.0));
    Ok(json!({
        "anchor_id": whole.id(anchor),
        "block_ids": blocks,
        "split_ids": splits.collect::<Vec<_>>(),
        "revision": whole.view.view(),
    }))
}

impl Line {
    async fn open(
        &mut self,
        new: &New,
        at: PlaceAt,
    ) -> Result<(wire::Made, wire::Applied), ApiError> {
        let applied = self.apply(&Request::open(&new.opening, at, None)).await?;
        let made = applied.blocks.first().ok_or_else(nothing_made)?;
        let made = made.known.clone();
        self.type_first(&applied.blocks, &[new]).await?;
        Ok((made, applied))
    }

    /// Type each new block's `initial_input`.
    async fn type_first(
        &mut self,
        made: &[wire::Kept<wire::Made>],
        news: &[&New],
    ) -> Result<(), ApiError> {
        for (made, new) in made.iter().zip(news) {
            if let Some(text) = &new.initial_input {
                self.type_text(made.block, text).await?;
            }
        }
        Ok(())
    }
}

fn nothing_made() -> ApiError {
    internal("the server made it but named nothing")
}

fn id_of(made: &wire::Made) -> String {
    format!("block:{}", made.alias.0)
}

/// What is said of a new window.
fn window(
    applied: &wire::Applied,
    session: SessionKey,
    tab: wire::TabKey,
    made: &[wire::Kept<wire::Made>],
) -> Value {
    json!({
        "window_id": format!("window:{session}/{tab}"),
        "block_ids": made.iter().map(|made| id_of(made)).collect::<Vec<_>>(),
        "revision": revision(applied, session),
    })
}

fn initial_windows(args: &Args) -> Result<Vec<Window>, ApiError> {
    let windows = match args.get("initial_windows") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(windows)) => windows,
        Some(_) => return Err(ApiError::bad_request("initial_windows must be a list")),
    };
    let table = || ApiError::bad_request("each initial window must be a table");
    let windows = windows.iter().map(|window| {
        let window = window.as_object().ok_or_else(table)?;
        window_to_make(window)
    });
    windows.collect()
}

/// `window_label` and `layout`.
fn window_to_make(args: &Args) -> Result<Window, ApiError> {
    let spec = spec(args)?;
    let layout = spec.filter_map(&mut |new| {
        Some(OpenStack {
            blocks: vec![new.opening.clone()],
            front: 0,
        })
    });
    let tab = OpenTab {
        name: args::optional(args, "window_label")?.map(str::to_owned),
        locked: false,
        layout: layout.ok_or_else(|| ApiError::bad_request("layout has no blocks"))?,
    };
    Ok((tab, spec))
}

/// `layout`, or a single shell when it is left out.
fn spec(args: &Args) -> Result<LayoutNode<New>, ApiError> {
    match args.get("layout") {
        None | Some(Value::Null) => Ok(LayoutNode::Leaf(block_to_make(&Map::new())?)),
        Some(layout) => node(layout),
    }
}

/// `{block = {...}}` or `{split = {...}}`.
fn node(value: &Value) -> Result<LayoutNode<New>, ApiError> {
    let table = |value: &Value, what| {
        let why = || ApiError::bad_request(format!("{what} must be a table"));
        value.as_object().cloned().ok_or_else(why)
    };
    let of = table(value, "layout")?;
    if let Some(block) = of.get("block") {
        let block = if block.is_null() {
            Map::new()
        } else {
            table(block, "block")?
        };
        return block_to_make(&block).map(LayoutNode::Leaf);
    }
    let Some(split) = of.get("split") else {
        return Err(ApiError::bad_request("a layout node needs block or split"));
    };
    let split = table(split, "split")?;
    let side = |name| {
        let missing = || ApiError::bad_request(format!("split needs {name}"));
        split.get(name).ok_or_else(missing).and_then(node)
    };
    Ok(LayoutNode::split(
        axis(&split)?.unwrap_or(Axis::Row),
        share(&split)?,
        side("before")?,
        side("after")?,
    ))
}

fn first_of(spec: &LayoutNode<New>) -> Result<&New, ApiError> {
    let missing = || ApiError::bad_request("layout has no blocks");
    spec.leaves().first().copied().ok_or_else(missing)
}

/// `direction`: horizontal is side by side.
pub(super) fn axis(args: &Args) -> Result<Option<Axis>, ApiError> {
    match args.get("direction") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(word)) if word == "horizontal" => Ok(Some(Axis::Row)),
        Some(Value::String(word)) if word == "vertical" => Ok(Some(Axis::Column)),
        Some(other) => Err(ApiError::bad_request(format!(
            "direction must be horizontal or vertical, not {other}"
        ))),
    }
}

/// `ratio`: the part of the first side, a half when it is left out.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "it is between 0 and 1"
)]
pub(super) fn share(args: &Args) -> Result<Share, ApiError> {
    let Some(ratio) = args.get("ratio").filter(|ratio| !ratio.is_null()) else {
        return Ok(Share::HALF);
    };
    let ratio = ratio.as_f64().filter(|ratio| *ratio > 0.0 && *ratio < 1.0);
    let ratio =
        ratio.ok_or_else(|| ApiError::bad_request("ratio must be a number between 0 and 1"))?;
    let part = (ratio * f64::from(Share::WHOLE)).round() as u16;
    Ok(Share::new(part.clamp(1, Share::WHOLE - 1)).unwrap_or(Share::HALF))
}

/// `flavor`, `options` and `label` of one block.
fn block_to_make(block: &Args) -> Result<New, ApiError> {
    let flavor = args::optional(block, "flavor")?;
    let foreign = flavor.filter(|flavor| !makes(flavor));
    let mut new = match foreign {
        Some(kind) => made_by(kind, block)?,
        None => terminal_to_make(launch::parse_options(block.get("options"))?)?,
    };
    new.opening.block.name = args::optional(block, "label")?.map(str::to_owned);
    Ok(new)
}

fn terminal_to_make(launch: Launch) -> Result<New, ApiError> {
    let opening = terminal(TerminalLaunch {
        argv: launch.argv,
        cwd: launch.cwd.map(PathBuf::from),
        ..TerminalLaunch::default()
    });
    Ok(New {
        opening: opening.map_err(|why| refused(&why))?,
        initial_input: launch.initial_input,
    })
}

/// A block of another kind: `flavor` as its `kind` says it, and its creator's
/// own `options`, written as `format` says.
fn made_by(kind: &str, block: &Args) -> Result<New, ApiError> {
    let nonsense = || ApiError::bad_request(format!("flavor must be CREATOR/FLAVOR, not {kind:?}"));
    let (creator, flavor) = kind.split_once('/').ok_or_else(nonsense)?;
    let made_by = FlavorRef {
        creator: creator.parse().map_err(|_| nonsense())?,
        flavor: flavor.parse().map_err(|_| nonsense())?,
        from: None,
        base: None,
    };
    let options = Opaque {
        format: args::required(block, "format")?.into(),
        bytes: written(block.get("options")).into(),
    };
    Ok(New {
        opening: Opening::new(made_by, options),
        initial_input: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(value: &Value) -> Args {
        value.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn a_layout_is_read_with_its_shares() {
        let read = node(&json!({ "split": {
            "direction": "vertical", "ratio": 0.25,
            "before": { "block": { "label": "top" } },
            "after": { "block": {} },
        }}));
        let Ok(LayoutNode::Split(split)) = read else {
            panic!("not a split");
        };
        assert_eq!((split.axis, split.share.get()), (Axis::Column, 2500));
        assert_eq!(
            split.first.leaves()[0].opening.block.name.as_deref(),
            Some("top")
        );
    }

    #[test]
    fn nonsense_is_a_bad_request() {
        for layout in [json!([]), json!({}), json!({ "split": { "before": {} } })] {
            assert_eq!(node(&layout).unwrap_err().code, "bad_request", "{layout}");
        }
        for ratio in [json!(0), json!(1), json!("half")] {
            assert!(share(&args(&json!({ "ratio": ratio }))).is_err());
        }
        assert!(axis(&args(&json!({ "direction": "up" }))).is_err());
    }

    #[test]
    fn a_block_of_another_kind_has_its_own_options() {
        let page = args(&json!({
            "flavor": "acme.page/page", "format": "acme.page/1", "options": { "at": "x" },
        }));
        let Ok(new) = block_to_make(&page) else {
            panic!("refused");
        };
        assert_eq!(new.opening.block.made_by.creator.as_str(), "acme.page");
        assert_eq!(&*new.opening.options.bytes, br#"{"at":"x"}"#);
        let without = args(&json!({ "flavor": "acme.page/page" }));
        assert_eq!(block_to_make(&without).unwrap_err().code, "bad_request");
    }
}
