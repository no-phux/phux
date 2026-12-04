//! Rex layout tables (`rex.layout.*`) and split-tree edits, without I/O.

use phux_client::layout::{LayoutNode, SplitDir};
use phux_protocol::ids::ResourceId;
use serde_json::{Map, Value};

use crate::host::ApiError;

use super::view::CREATOR;

/// What to run in one new block.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Launch {
    /// The program and its arguments; empty for the server's default shell.
    pub(super) argv: Vec<String>,
    /// The working directory.
    pub(super) cwd: Option<String>,
    /// The block's label.
    pub(super) label: Option<String>,
    /// Text typed into the block once it starts.
    pub(super) initial_input: Option<String>,
}

/// A layout to create: a block, or two layouts split.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Spec {
    /// One block.
    Block(Launch),
    /// Two layouts side by side or stacked.
    Split {
        /// Horizontal is side by side.
        dir: SplitDir,
        /// The share `before` gets.
        ratio: f32,
        /// The left or top layout.
        before: Box<Self>,
        /// The right or bottom layout.
        after: Box<Self>,
    },
}

impl Spec {
    /// The block a layout starts with, which takes the layout's whole space
    /// before its splits divide it.
    pub(super) fn first(&self) -> &Launch {
        match self {
            Self::Block(launch) => launch,
            Self::Split { before, .. } => before.first(),
        }
    }
}

/// The default shell block.
pub(super) fn shell() -> Spec {
    Spec::Block(Launch::default())
}

/// Parses a Rex layout node: `{block = {...}}` or `{split = {...}}`.
pub(super) fn parse(value: &Value) -> Result<Spec, ApiError> {
    let node = value
        .as_object()
        .ok_or_else(|| ApiError::bad_request("layout must be a table"))?;
    if let Some(block) = node.get("block") {
        return parse_block(block).map(Spec::Block);
    }
    if let Some(split) = node.get("split") {
        return parse_split(split);
    }
    Err(ApiError::bad_request("a layout node needs block or split"))
}

fn parse_split(value: &Value) -> Result<Spec, ApiError> {
    let split = value
        .as_object()
        .ok_or_else(|| ApiError::bad_request("split must be a table"))?;
    let dir = parse_direction(split.get("direction"))?.unwrap_or(SplitDir::Horizontal);
    let ratio = parse_ratio(split.get("ratio"))?;
    let side = |name: &str| {
        split
            .get(name)
            .ok_or_else(|| ApiError::bad_request(format!("split needs {name}")))
            .and_then(parse)
            .map(Box::new)
    };
    Ok(Spec::Split {
        dir,
        ratio,
        before: side("before")?,
        after: side("after")?,
    })
}

/// Rex's `direction` word; `None` when absent.
pub(super) fn parse_direction(value: Option<&Value>) -> Result<Option<SplitDir>, ApiError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(word)) if word == "horizontal" => Ok(Some(SplitDir::Horizontal)),
        Some(Value::String(word)) if word == "vertical" => Ok(Some(SplitDir::Vertical)),
        Some(other) => Err(ApiError::bad_request(format!(
            "direction must be horizontal or vertical, not {other}"
        ))),
    }
}

/// A ratio strictly between 0 and 1, 0.5 when absent.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a ratio in (0, 1) fits an f32"
)]
pub(super) fn parse_ratio(value: Option<&Value>) -> Result<f32, ApiError> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Ok(0.5);
    };
    value
        .as_f64()
        .filter(|ratio| *ratio > 0.0 && *ratio < 1.0)
        .map(|ratio| ratio as f32)
        .ok_or_else(|| ApiError::bad_request("ratio must be a number between 0 and 1"))
}

fn parse_block(value: &Value) -> Result<Launch, ApiError> {
    let empty = Map::new();
    let block = match value {
        Value::Object(block) => block,
        Value::Null => &empty,
        _ => return Err(ApiError::bad_request("block must be a table")),
    };
    check_flavor(block.get("flavor"))?;
    let mut launch = parse_options(block.get("options"))?;
    launch.label = string(block.get("label"), "label")?;
    Ok(launch)
}

/// phux makes Terminals only.
pub(super) fn check_flavor(flavor: Option<&Value>) -> Result<(), ApiError> {
    match flavor {
        None | Some(Value::Null) => Ok(()),
        Some(Value::String(name)) if name.starts_with(CREATOR) => Ok(()),
        Some(other) => Err(ApiError::unsupported(&format!("block flavor {other}"))),
    }
}

/// A terminal's options: `command`, `shell`, `cwd`, `initial_input`.
/// `exit` is accepted and ignored: phux removes a pane whose program exits.
pub(super) fn parse_options(value: Option<&Value>) -> Result<Launch, ApiError> {
    let empty = Map::new();
    let options = match value {
        Some(Value::Object(options)) => options,
        None | Some(Value::Null) => &empty,
        Some(_) => return Err(ApiError::bad_request("options must be a table")),
    };
    let command = command(options.get("command"))?;
    let shell = string(options.get("shell"), "shell")?;
    Ok(Launch {
        argv: argv(command, shell.as_deref()),
        cwd: string(options.get("cwd"), "cwd")?,
        label: None,
        initial_input: string(options.get("initial_input"), "initial_input")?,
    })
}

/// `command` as a list of words; a string is one shell command line.
fn command(value: Option<&Value>) -> Result<Option<Command>, ApiError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(line)) => Ok(Some(Command::Line(line.clone()))),
        Some(Value::Array(words)) => words
            .iter()
            .map(|word| word.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
            .map(|words| Some(Command::Words(words)))
            .ok_or_else(|| ApiError::bad_request("command must be a list of strings")),
        Some(_) => Err(ApiError::bad_request("command must be a list of strings")),
    }
}

/// A command as Rex accepts it.
enum Command {
    /// A list: the program and its arguments.
    Words(Vec<String>),
    /// A string: a line for a shell.
    Line(String),
}

/// The argv phux runs. `shell = "none"` runs the words directly; any other
/// named shell runs them as `shell -c LINE`; with no shell the words run
/// directly, as phux runs every argv.
fn argv(command: Option<Command>, shell: Option<&str>) -> Vec<String> {
    let named = shell.filter(|shell| !shell.is_empty() && *shell != "none");
    match (command, named) {
        (None, None) => Vec::new(),
        (None, Some(shell)) => vec![shell.to_owned()],
        (Some(Command::Words(words)), None) => words,
        (Some(Command::Words(words)), Some(shell)) => {
            let line = words.iter().map(|word| quote(word)).collect::<Vec<_>>();
            vec![shell.to_owned(), "-c".to_owned(), line.join(" ")]
        }
        (Some(Command::Line(line)), shell) => {
            vec![shell.unwrap_or("/bin/sh").to_owned(), "-c".to_owned(), line]
        }
    }
}

/// One word quoted for a POSIX shell.
fn quote(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_./=:,+@%".contains(&byte));
    if plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

fn string(value: Option<&Value>, name: &str) -> Result<Option<String>, ApiError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(ApiError::bad_request(format!("{name} must be a string"))),
    }
}

/// The tree with the border between `before` and `after` along `dir` moved
/// to `ratio`: the innermost such split. `None` when there is none.
pub(super) fn set_border(
    tree: &LayoutNode,
    dir: SplitDir,
    (before, after): (&ResourceId, &ResourceId),
    ratio: f32,
) -> Option<LayoutNode> {
    let LayoutNode::Split {
        dir: own,
        ratio: old,
        left,
        right,
    } = tree
    else {
        return None;
    };
    let rebuild = |left: LayoutNode, right: LayoutNode, ratio: f32| LayoutNode::Split {
        dir: *own,
        ratio,
        left: Box::new(left),
        right: Box::new(right),
    };
    if let Some(left) = set_border(left, dir, (before, after), ratio) {
        return Some(rebuild(left, (**right).clone(), *old));
    }
    if let Some(right) = set_border(right, dir, (before, after), ratio) {
        return Some(rebuild((**left).clone(), right, *old));
    }
    let spans = left.leaves().contains(&before) && right.leaves().contains(&after);
    (*own == dir && spans).then(|| rebuild((**left).clone(), (**right).clone(), ratio))
}

/// The path (`0` before, `1` after) of the innermost split with `a` on one
/// side and `b` on the other, as split ids spell it.
pub(super) fn common_split(tree: &LayoutNode, a: &ResourceId, b: &ResourceId) -> Option<String> {
    let LayoutNode::Split { left, right, .. } = tree else {
        return None;
    };
    for (step, child) in [('0', left), ('1', right)] {
        if let Some(rest) = common_split(child, a, b) {
            return Some(format!("{step}{rest}"));
        }
    }
    let (left, right) = (left.leaves(), right.leaves());
    let across =
        (left.contains(&a) && right.contains(&b)) || (left.contains(&b) && right.contains(&a));
    across.then(String::new)
}

#[cfg(test)]
mod tests;
