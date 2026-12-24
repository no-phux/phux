//! `ResolvedAction` argument parsers and the pure workspace/kill
//! helpers they feed.

use crate::render::overlay::copy_mode::FAR;
use phux_protocol::ResourceId;
use phux_protocol::ids::SessionId;
use phux_protocol::wire::frame::{Command, FrameKind, TerminalSignal};

use crate::layout::{ArrangementDoc, Direction, SplitDir};

pub(super) fn bare_action(action: &str) -> phux_config::keybind::ResolvedAction {
    crate::attach::resolved(action, std::collections::BTreeMap::new())
}

pub(super) fn select_window_action(index: usize) -> Option<phux_config::keybind::ResolvedAction> {
    let mut action = bare_action("select-tab");
    action.args.insert(
        "index".to_owned(),
        toml::Value::Integer(i64::try_from(index).ok()?),
    );
    Some(action)
}

/// A click on tab `index`: `select-tab { index, toggle = true }`, which
/// goes back to the last tab when `index` is the one shown.
pub(super) fn tab_click_action(index: usize) -> Option<phux_config::keybind::ResolvedAction> {
    let mut action = select_window_action(index)?;
    action
        .args
        .insert("toggle".to_owned(), toml::Value::Boolean(true));
    Some(action)
}

/// Map a press on the status-bar row to its action: a tab commits
/// `select-tab`, the `switch` chip the fleet, a navigation hint its
/// action. The hit test lives with the painter, so targets match the paint.
pub(in crate::attach) fn bar_click_action(
    painter: Option<&crate::render::chrome::status_bar::StatusBarPainter>,
    x: u16,
) -> Option<phux_config::keybind::ResolvedAction> {
    use crate::render::chrome::status_bar::widgets::CellHit;
    match painter?.hit_at(x)? {
        CellHit::Window(index) => tab_click_action(index),
        CellHit::Switch => Some(bare_action("agent-fleet")),
        CellHit::Action(action) => Some(bare_action(action)),
    }
}

/// `focus-pane { tab, pane }`: the pane at DFS leaf ordinal `pane` of
/// tab `window`.
pub(super) fn focus_pane_action(
    window: usize,
    pane: usize,
) -> Option<phux_config::keybind::ResolvedAction> {
    let mut action = bare_action("focus-pane");
    action.args.insert(
        "tab".to_owned(),
        toml::Value::Integer(i64::try_from(window).ok()?),
    );
    action.args.insert(
        "pane".to_owned(),
        toml::Value::Integer(i64::try_from(pane).ok()?),
    );
    Some(action)
}

/// Flatten a workspace deterministically: window order, then DFS leaf order.
pub(super) fn ordered_workspace_panes(workspace: &ArrangementDoc) -> Vec<(usize, ResourceId)> {
    workspace
        .groups
        .iter()
        .enumerate()
        .flat_map(|(window, state)| {
            state
                .state
                .tree
                .as_ref()
                .map_or_default(crate::layout::leaves)
                .into_iter()
                .map(move |id| (window, id))
        })
        .collect()
}

/// Apply a resolved local focus target without producing shared-layout state.
pub(super) fn focus_terminal(workspace: &mut ArrangementDoc, window: usize, target: ResourceId) {
    workspace.select(window);
    if let Some(state) = workspace.active_group_mut() {
        state.focus = Some(target);
    }
}

/// Pull a `Direction` out of a [`phux_config::keybind::ResolvedAction`]'s `direction = "..."`
/// arg.
pub(in crate::attach) fn direction_arg(
    resolved: &phux_config::keybind::ResolvedAction,
) -> Option<Direction> {
    let s = resolved.args.get("direction")?.as_str()?;
    match s {
        "up" => Some(Direction::Up),
        "down" => Some(Direction::Down),
        "left" => Some(Direction::Left),
        "right" => Some(Direction::Right),
        // `split-pane direction=horizontal|vertical` uses a different
        // axis vocabulary; this helper is only for focus/resize.
        _ => None,
    }
}

/// `from` moved `delta` slots, clamped to `0..len`.
pub(in crate::attach) fn offset_index(from: usize, delta: i64, len: usize) -> usize {
    let last = len.saturating_sub(1);
    let magnitude = usize::try_from(delta.unsigned_abs()).unwrap_or(usize::MAX);
    if delta < 0 {
        from.saturating_sub(magnitude)
    } else {
        from.saturating_add(magnitude).min(last)
    }
}

/// How many lines a scroll action moves a pane of so many rows, up when it is
/// less than 0. A page is the rows less one, as copy mode pages.
pub(in crate::attach) fn scroll_lines(action: &str, rows: u16) -> isize {
    let page = isize::try_from(rows.saturating_sub(1).max(1)).unwrap_or(1);
    let half = (page / 2).max(1);
    match action {
        "scroll-page-up" => -page,
        "scroll-page-down" => page,
        "scroll-half-page-up" => -half,
        "scroll-half-page-down" => half,
        "scroll-to-top" => -FAR,
        _ => FAR,
    }
}

/// The `amount = N` arg, clamped to `i16` (an absurd amount then fails the
/// resize underflow guard).
#[allow(clippy::cast_possible_truncation)]
pub(in crate::attach) fn amount_arg(
    resolved: &phux_config::keybind::ResolvedAction,
) -> Option<i16> {
    let v = resolved.args.get("amount")?.as_integer()?;
    Some(v.clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16)
}

/// Pull a window index out of a [`phux_config::keybind::ResolvedAction`]'s `index = N` arg.
/// Negative or non-integer values yield `None` (the caller bells).
pub(in crate::attach) fn index_arg(
    resolved: &phux_config::keybind::ResolvedAction,
) -> Option<usize> {
    usize_arg(resolved, "index")
}

/// The tab index of `focus-pane` and `switch-session`: `tab = N`, or the
/// older `window = N` a config may still write.
pub(super) fn tab_arg(resolved: &phux_config::keybind::ResolvedAction) -> Option<usize> {
    let key = if resolved.args.contains_key("tab") {
        "tab"
    } else {
        "window"
    };
    usize_arg(resolved, key)
}

/// A non-negative integer arg `key = N`; anything else is `None`.
pub(super) fn usize_arg(
    resolved: &phux_config::keybind::ResolvedAction,
    key: &str,
) -> Option<usize> {
    let v = resolved.args.get(key)?.as_integer()?;
    usize::try_from(v).ok()
}

pub(in crate::attach) fn name_arg(
    resolved: &phux_config::keybind::ResolvedAction,
) -> Option<String> {
    resolved.args.get("name")?.as_str().map(ToOwned::to_owned)
}

/// The `switch-session` `id = N` arg: a painted row's stable session id, so
/// a rename cannot retarget the click.
pub(super) fn session_id_arg(resolved: &phux_config::keybind::ResolvedAction) -> Option<SessionId> {
    let v = resolved.args.get("id")?.as_integer()?;
    u32::try_from(v).ok().map(SessionId::new)
}

/// The `switch-session` `resource = "@N" | "host/@N"` arg, for rows that
/// navigate by pane identity rather than TUI indices.
pub(super) fn resource_id_arg(
    resolved: &phux_config::keybind::ResolvedAction,
) -> Option<ResourceId> {
    let raw = str_arg(resolved, "resource")?;
    phux_client::selector::parse(&raw).ok()?.explicit_id()
}

/// `switch-session` args for a local session: the display name plus the
/// stable id when the caller knows it.
pub(super) fn switch_session_args(
    name: impl Into<String>,
    id: Option<SessionId>,
) -> std::collections::BTreeMap<String, toml::Value> {
    let mut args =
        std::collections::BTreeMap::from([("name".to_owned(), toml::Value::String(name.into()))]);
    if let Some(id) = id {
        args.insert("id".to_owned(), toml::Value::Integer(i64::from(id.get())));
    }
    args
}

/// The `switch-host { host, name }` action that re-attaches this
/// terminal to session `name` on machine `host` (a `phux.hosts/v1` row name).
pub(super) fn switch_host_action(
    host: impl Into<String>,
    name: impl Into<String>,
) -> phux_config::keybind::ResolvedAction {
    crate::attach::resolved(
        "switch-host",
        std::collections::BTreeMap::from([
            ("host".to_owned(), toml::Value::String(host.into())),
            ("name".to_owned(), toml::Value::String(name.into())),
        ]),
    )
}

/// Pull an arbitrary string arg out of a
/// [`phux_config::keybind::ResolvedAction`] (phux-r82.5: `plugin` /
/// `action` on `plugin-action`).
pub(in crate::attach) fn str_arg(
    resolved: &phux_config::keybind::ResolvedAction,
    key: &str,
) -> Option<String> {
    resolved.args.get(key)?.as_str().map(ToOwned::to_owned)
}

/// The `mouse` argument of `set-pane`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PaneMouseArg {
    /// Opt the pane back in to client mouse handling.
    On,
    /// Opt the pane out (`set-pane mouse off`, ADR-0048's escape hatch).
    Off,
    /// Flip the pane's current state (the palette default).
    Toggle,
}

/// The `set-pane` `mouse` arg: `on`/`off`/`toggle` or a boolean.
pub(super) fn mouse_arg(resolved: &phux_config::keybind::ResolvedAction) -> Option<PaneMouseArg> {
    match resolved.args.get("mouse")? {
        toml::Value::String(s) => match s.as_str() {
            "on" => Some(PaneMouseArg::On),
            "off" => Some(PaneMouseArg::Off),
            "toggle" => Some(PaneMouseArg::Toggle),
            _ => None,
        },
        toml::Value::Boolean(b) => Some(if *b {
            PaneMouseArg::On
        } else {
            PaneMouseArg::Off
        }),
        _ => None,
    }
}

/// The `split-pane` `direction` arg. It names the DIVIDER (tmux wording):
/// `vertical` means side-by-side panes, which is `SplitDir::Horizontal`;
/// `horizontal` means stacked, `SplitDir::Vertical`.
pub(in crate::attach) fn split_dir_arg(
    resolved: &phux_config::keybind::ResolvedAction,
) -> Option<SplitDir> {
    let s = resolved.args.get("direction")?.as_str()?;
    match s {
        "horizontal" => Some(SplitDir::Vertical),
        "vertical" => Some(SplitDir::Horizontal),
        _ => None,
    }
}

/// The `signal-terminal` `signal` arg.
pub(super) fn signal_arg(
    resolved: &phux_config::keybind::ResolvedAction,
) -> Option<TerminalSignal> {
    match resolved.args.get("signal")?.as_str()? {
        "interrupt" => Some(TerminalSignal::Interrupt),
        "freeze" => Some(TerminalSignal::Freeze),
        "resume" => Some(TerminalSignal::Resume),
        "terminate" => Some(TerminalSignal::Terminate),
        "kill" => Some(TerminalSignal::Kill),
        _ => None,
    }
}

/// The correlated `KILL_RESOURCE` that closes `target` whatever it runs
/// (tmux `kill-pane`). A `TerminalNotFound` refusal proves a stale leaf is
/// dead so it can be folded out.
pub(super) fn kill_resource_frame(target: &ResourceId, request_id: u32) -> FrameKind {
    FrameKind::Command {
        request_id,
        command: Command::KillResource {
            terminal_id: target.clone(),
            // ADR-0109 idempotency keys are for retried kills across a
            // reconnect; a keystroke-driven kill is sent once.
            operation_id: None,
        },
    }
}
