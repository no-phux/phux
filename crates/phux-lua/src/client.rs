//! What only a client can do for Lua, in one vocabulary for every client.
//!
//! Rex's client actions (`pane.zoom`, `client.tab.goto`) and the session
//! methods that change what a person sees (`session.focus_direction`,
//! `session.new_layer`) become a [`ClientOp`]. phux keeps focus, zoom, and
//! floating panes inside each client, so the client that ran the action
//! performs them; a server can't.

use serde_json::Value;

use crate::host::Args;
use crate::keys::Chord;

/// A direction for splits, focus, moves, and resizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Left.
    Left,
    /// Right.
    Right,
    /// Up.
    Up,
    /// Down.
    Down,
}

impl Direction {
    /// Parses Rex's direction word.
    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "left" => Self::Left,
            "right" => Self::Right,
            "up" => Self::Up,
            "down" => Self::Down,
            _ => return None,
        })
    }
}

/// A floating pane, from `session.new_layer` or `pane.new_floating`.
#[derive(Debug, Clone, PartialEq)]
pub struct Float {
    /// The program and its arguments; empty for a shell.
    pub command: Vec<String>,
    /// Its working directory.
    pub cwd: Option<String>,
    /// Environment variables to set.
    pub env: Vec<(String, String)>,
    /// The pane's label.
    pub label: Option<String>,
    /// `[x, y, width, height]` as fractions of the window, when given.
    pub bounds: Option<[f64; 4]>,
    /// Whether the new pane takes focus.
    pub focus: bool,
    /// Text typed into it once it starts.
    pub initial_input: Option<String>,
}

/// One thing a client does for Lua.
#[derive(Debug, Clone, PartialEq)]
pub enum ClientOp {
    /// Split the focused pane, the new pane on this side.
    Split(Direction),
    /// Focus the nearest pane in a direction.
    Focus(Direction),
    /// Focus the next pane.
    FocusNext,
    /// Focus the previous pane.
    FocusPrevious,
    /// Focus a pane by id.
    FocusBlock(String),
    /// Zoom a pane: toggle, or set when `Some`.
    Zoom(Option<bool>),
    /// Move the border of the focused pane.
    Resize {
        /// Which way.
        direction: Direction,
        /// How many cells.
        amount: u16,
    },
    /// Move the focused pane.
    Move(Direction),
    /// Close the focused pane.
    ClosePane,
    /// Send a key to the focused pane.
    SendKey(Chord),
    /// Open a tab.
    NewTab,
    /// Close the tab.
    CloseTab,
    /// Show the next tab.
    NextTab,
    /// Show the previous tab.
    PreviousTab,
    /// Show the tab at this 1-based index.
    GotoTab(usize),
    /// Show a tab by id.
    FocusWindow(String),
    /// Rename the tab, asking for the name.
    RenameTab,
    /// Rename the pane, asking for the name.
    RenamePane,
    /// Open a session.
    NewSession,
    /// Show the next session.
    NextSession,
    /// Show the previous session.
    PreviousSession,
    /// Choose a session from a list.
    SwitchSession,
    /// Show a session, and optionally one of its tabs.
    SelectSession {
        /// The session.
        session_id: String,
        /// The tab.
        window_id: Option<String>,
    },
    /// Toggle the command palette.
    Palette,
    /// Open a URL.
    OpenUrl(String),
    /// Open a floating pane.
    Float(Float),
    /// Open a floating layer and return its ids after the popup starts.
    NewLayer(Float),
    /// Close a floating pane by its layer id.
    CloseLayer(String),
    /// An action this vocabulary doesn't know; the client decides.
    Other {
        /// Its name.
        name: String,
        /// Its arguments.
        args: Args,
    },
}

fn text(args: &Args, key: &str) -> Option<String> {
    args.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn direction(args: &Args) -> Option<Direction> {
    args.get("direction")
        .and_then(Value::as_str)
        .and_then(Direction::parse)
}

fn suffix_direction(name: &str, prefix: &str) -> Option<Direction> {
    name.strip_prefix(prefix).and_then(Direction::parse)
}

/// The op for a Rex client action such as `pane.split` or `client.tab.goto`.
#[must_use]
pub fn from_action(name: &str, args: &Args) -> ClientOp {
    if let Some(op) = directional(name, args) {
        return op;
    }
    let other = || ClientOp::Other {
        name: name.to_owned(),
        args: args.clone(),
    };
    match name {
        "pane.zoom" => ClientOp::Zoom(None),
        "pane.focus_next" => ClientOp::FocusNext,
        "pane.focus_previous" => ClientOp::FocusPrevious,
        "pane.close" => ClientOp::ClosePane,
        "pane.rename" => ClientOp::RenamePane,
        "pane.send_key" => text(args, "key")
            .and_then(|k| Chord::parse(&k).ok())
            .map_or_else(other, ClientOp::SendKey),
        "pane.new_floating" => ClientOp::Float(Float {
            command: Vec::new(),
            cwd: None,
            env: Vec::new(),
            label: None,
            bounds: None,
            focus: true,
            initial_input: None,
        }),
        "client.tab.new" => ClientOp::NewTab,
        "client.tab.close" => ClientOp::CloseTab,
        "client.tab.next" => ClientOp::NextTab,
        "client.tab.previous" => ClientOp::PreviousTab,
        "client.tab.rename" => ClientOp::RenameTab,
        "client.tab.goto" => args
            .get("index")
            .and_then(Value::as_u64)
            .and_then(|i| usize::try_from(i).ok())
            .map_or_else(other, ClientOp::GotoTab),
        "session.new" => ClientOp::NewSession,
        "session.next" => ClientOp::NextSession,
        "session.previous" => ClientOp::PreviousSession,
        "session.switch" => ClientOp::SwitchSession,
        "session.select" => {
            text(args, "session_id").map_or_else(other, |session_id| ClientOp::SelectSession {
                session_id,
                window_id: text(args, "window_id"),
            })
        }
        "client.palette.toggle" => ClientOp::Palette,
        "client.url.open" => text(args, "url").map_or_else(other, ClientOp::OpenUrl),
        _ => other(),
    }
}

/// `pane.split`, `pane.split.left`, `pane.focus`, `pane.resize`, `pane.move`
/// and their direction-suffixed forms.
fn directional(name: &str, args: &Args) -> Option<ClientOp> {
    let pick = |base: &str| {
        if name == base {
            direction(args)
        } else {
            suffix_direction(name, &format!("{base}."))
        }
    };
    if let Some(d) = pick("pane.split") {
        return Some(ClientOp::Split(d));
    }
    if let Some(d) = pick("pane.focus") {
        return Some(ClientOp::Focus(d));
    }
    if let Some(d) = pick("pane.move") {
        return Some(ClientOp::Move(d));
    }
    if name == "pane.resize" {
        let amount = args
            .get("amount")
            .and_then(Value::as_u64)
            .and_then(|n| u16::try_from(n).ok())
            .unwrap_or(1);
        return direction(args).map(|direction| ClientOp::Resize { direction, amount });
    }
    None
}

/// The op for a session method only a client can perform, or `None` for a
/// method the server handles.
#[must_use]
pub fn from_method(method: &str, args: &Args) -> Option<ClientOp> {
    Some(match method {
        "session.focus_direction" => ClientOp::Focus(direction(args)?),
        "session.focus_block" => ClientOp::FocusBlock(text(args, "block_id")?),
        "session.focus_next_pane" => ClientOp::FocusNext,
        "session.focus_previous_pane" => ClientOp::FocusPrevious,
        "session.focus_window" => ClientOp::FocusWindow(text(args, "window_id")?),
        "session.focus_next_window" => ClientOp::NextTab,
        "session.focus_previous_window" => ClientOp::PreviousTab,
        "session.zoom_block" => ClientOp::Zoom(args.get("zoomed").and_then(Value::as_bool)),
        "session.new_layer" => ClientOp::NewLayer(layer(args)),
        "session.close_layer" => ClientOp::CloseLayer(text(args, "layer_id")?),
        _ => return None,
    })
}

/// A `session.new_layer` request as a [`Float`]. Only the layout's first
/// block is shown; a floating layer with splits floats its first pane.
fn layer(args: &Args) -> Float {
    let block = first_block(args.get("layout"));
    let options = block
        .and_then(|b| b.get("options"))
        .and_then(Value::as_object);
    let strings = |v: Option<&Value>| -> Vec<String> {
        v.and_then(Value::as_array).map_or_default(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
    };
    let bounds = args.get("bounds").and_then(Value::as_array).and_then(|b| {
        let n: Vec<f64> = b.iter().filter_map(Value::as_f64).collect();
        <[f64; 4]>::try_from(n).ok()
    });
    let env = options
        .and_then(|o| o.get("env"))
        .and_then(Value::as_object)
        .map_or_default(|env| {
            env.iter()
                .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_owned())))
                .collect()
        });
    Float {
        command: strings(options.and_then(|o| o.get("command"))),
        cwd: options
            .and_then(|o| o.get("cwd"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        env,
        label: block
            .and_then(|b| b.get("label"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        bounds,
        focus: args.get("focus").and_then(Value::as_bool).unwrap_or(true),
        initial_input: options
            .and_then(|o| o.get("initial_input"))
            .and_then(Value::as_str)
            .map(str::to_owned),
    }
}

fn first_block(layout: Option<&Value>) -> Option<&Value> {
    let layout = layout?;
    if let Some(block) = layout.get("block") {
        return Some(block);
    }
    let split = layout.get("split")?;
    first_block(split.get("before")).or_else(|| first_block(split.get("after")))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn args(v: &Value) -> Args {
        v.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn actions_normalize() {
        assert_eq!(
            from_action("pane.split", &args(&json!({"direction": "down"}))),
            ClientOp::Split(Direction::Down)
        );
        assert_eq!(
            from_action("pane.focus.left", &Args::new()),
            ClientOp::Focus(Direction::Left)
        );
        assert_eq!(
            from_action(
                "pane.resize",
                &args(&json!({"direction": "up", "amount": 3}))
            ),
            ClientOp::Resize {
                direction: Direction::Up,
                amount: 3
            }
        );
        assert!(matches!(
            from_action("pane.send_key", &args(&json!({"key": "ctrl+l"}))),
            ClientOp::SendKey(_)
        ));
        assert!(matches!(
            from_action("client.weird", &Args::new()),
            ClientOp::Other { .. }
        ));
    }

    #[test]
    fn layers_float_their_first_block() {
        let request = args(&json!({
            "bounds": [0.1, 0.1, 0.8, 0.8],
            "focus": true,
            "layout": {"block": {"flavor": "x", "label": "file-picker",
                "options": {"command": ["sh", "-c", "fzf"], "cwd": "/tmp"}}},
        }));
        let Some(ClientOp::NewLayer(float)) = from_method("session.new_layer", &request) else {
            panic!("not a float");
        };
        assert_eq!(float.command, vec!["sh", "-c", "fzf"]);
        assert_eq!(float.label.as_deref(), Some("file-picker"));
        assert_eq!(float.bounds, Some([0.1, 0.1, 0.8, 0.8]));
        assert_eq!(from_method("session.view", &Args::new()), None);
    }
}
