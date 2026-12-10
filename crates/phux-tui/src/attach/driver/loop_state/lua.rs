//! What the Lua thread asks of this client: actions only a client can take,
//! questions for the person, and lines worth showing.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use phux_config::keybind::ResolvedAction;
use phux_lua::client::{ClientOp, Direction, Float};
use phux_lua::worker::Request;
use phux_lua::{Answer, ApiError, Level, Prompt};
use phux_protocol::ResourceId;
use phux_protocol::wire::frame::{Command, CommandResult, FrameKind};
use serde_json::{Value, json};

use super::{AttachError, Connection, Notice, SidebarReservation, Step};
use crate::render::overlay::{PromptOverlay, SelectItem, SelectList};

/// What the Lua thread asked of this client and is waiting on.
#[derive(Default)]
pub(in crate::attach::driver::loop_state) struct LuaState {
    pub(in crate::attach::driver::loop_state) owner: crate::lua::Owner,
    /// Client ops, run with the next batch.
    pub(in crate::attach::driver::loop_state) ops: Vec<LuaOp>,
    /// Questions waiting until no other question is on screen.
    held: std::collections::VecDeque<HeldQuestion>,
    /// When the question on screen stops being answerable.
    pub(in crate::attach::driver::loop_state) asking_until: Option<Instant>,
    /// A pane a Lua call waits to focus.
    pub(in crate::attach::driver::loop_state) focus: Option<PendingFocus>,
    pub(super) float: Option<PendingFloat>,
}

/// How long a focus waits for a pane to reach this client's layout.
const FOCUS_WAIT: Duration = Duration::from_secs(2);
mod admission;
mod placement;
mod requests;

impl LuaState {
    fn clear_requests(&mut self) {
        for op in self.ops.drain(..) {
            let _ = op.reply.send(Err(ApiError::new(
                "stale",
                "Lua attach/catalog owner retired",
            )));
        }
        self.held.clear();
        self.focus = None;
        self.float = None;
        self.asking_until = None;
    }
}

/// A pane to focus once this client's layout has it.
pub(in crate::attach::driver::loop_state) struct PendingFocus {
    block: String,
    scope: phux_lua::Scope,
    reply: Sender<Result<Value, ApiError>>,
    pub(in crate::attach::driver::loop_state) until: Instant,
}

/// A Lua question waiting for the screen, and when its Lua stops waiting.
pub(in crate::attach::driver::loop_state) struct HeldQuestion {
    prompt: Prompt,
    scope: phux_lua::Scope,
    reply: Sender<Answer>,
    until: Instant,
}

const fn prompt_timeout(prompt: &Prompt) -> f64 {
    match prompt {
        Prompt::Input(text) | Prompt::Pick { text, .. } => text.timeout,
    }
}

/// A client op as the actions that carry it out, and where its result goes.
pub(in crate::attach::driver::loop_state) struct LuaOp {
    kind: LuaOpKind,
    scope: phux_lua::Scope,
    pub(in crate::attach::driver::loop_state) reply: Sender<Result<Value, ApiError>>,
}

enum LuaOpKind {
    Actions(Vec<ResolvedAction>),
    Move(Direction),
    Float(ResolvedAction),
    CloseLayer(ResourceId),
}

pub(super) struct PendingFloat {
    request: u32,
    reply: Sender<Result<Value, ApiError>>,
    operation: FloatOperation,
}

#[derive(Clone, Copy)]
enum FloatOperation {
    Open,
    Close,
}

fn action(name: &str, args: &[(&str, toml::Value)]) -> ResolvedAction {
    crate::attach::resolved(
        name,
        args.iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect::<BTreeMap<_, _>>(),
    )
}

fn text(s: &str) -> toml::Value {
    toml::Value::String(s.to_owned())
}

const fn word(direction: Direction) -> &'static str {
    match direction {
        Direction::Left => "left",
        Direction::Right => "right",
        Direction::Up => "up",
        Direction::Down => "down",
    }
}

/// `argv` as one `sh -c` line.
fn shell_line(argv: &[String]) -> String {
    argv.iter()
        .map(|arg| {
            let plain = !arg.is_empty()
                && arg
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_./=:,@%+".contains(&b));
            if plain {
                arg.clone()
            } else {
                format!("'{}'", arg.replace('\'', r"'\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A floating pane as a `popup`: its command, with its environment set and
/// a shell when it names none.
/// `rex_bin`, phux's `rex` for plugin scripts, goes in as `REX_BIN_DIR`
/// unless the float sets its own.
fn popup(float: &Float, rex_bin: Option<&std::path::Path>) -> ResolvedAction {
    let mut line = String::new();
    let own = float
        .env
        .iter()
        .any(|(key, _)| key == phux_lua::shim::REX_BIN_DIR);
    let rex = rex_bin.filter(|_| !own).map(|dir| {
        (
            phux_lua::shim::REX_BIN_DIR.to_owned(),
            dir.to_string_lossy().into_owned(),
        )
    });
    for (key, value) in rex.iter().chain(&float.env) {
        let name = !key.is_empty()
            && !key.starts_with(|c: char| c.is_ascii_digit())
            && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if name {
            let _ = write!(line, "{key}={} ", shell_line(std::slice::from_ref(value)));
        }
    }
    if float.command.is_empty() {
        // `sh` expands this; it is not a format string.
        #[allow(clippy::literal_string_with_formatting_args)]
        line.push_str("exec \"${SHELL:-sh}\"");
    } else {
        line.push_str("exec ");
        line.push_str(&shell_line(&float.command));
    }
    let mut args = vec![("command", toml::Value::String(line))];
    if let Some(cwd) = &float.cwd {
        args.push(("cwd", text(cwd)));
    }
    action("popup", &args)
}

impl super::SessionLoop {
    /// Start the Lua thread once a Lua file is known. It reaches the server
    /// over the attach's own socket; over SSH or QUIC it runs without one.
    pub(in crate::attach::driver::loop_state) fn start_lua(&mut self, conn: &Connection) -> bool {
        let socket = match self.control_dial.as_deref() {
            Some(crate::attach::Dial::Uds(path)) => Some(path.as_path()),
            _ => None,
        };
        if self.lua.owner.ensure(
            self.settings.lua_path.as_deref(),
            socket,
            conn.server_id(),
            self.settings.catalog.generation,
        ) {
            self.lua.clear_requests();
            return self.overlays.dismiss_expired();
        }
        false
    }

    /// Take what the Lua thread queued: show lines, ask questions, and run
    /// client ops through the input pipeline.
    pub(in crate::attach::driver::loop_state) async fn on_lua<W: crate::attach::RenderSink>(
        &mut self,
        conn: &mut Connection,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
    ) -> Result<Step, AttachError> {
        let mut notices = Vec::new();
        let mut asked = false;
        self.start_lua(conn);
        for request in self.lua.owner.drain() {
            asked |= self.accept_lua_request(request, &mut notices);
        }
        let bar_changed = self.show_notices(notices);
        if asked {
            self.paint_overlay(out, sidebar);
        } else if bar_changed && !self.overlays.is_active() {
            self.paint_bar_row(out, sidebar);
        }
        if self.lua.ops.is_empty() {
            return Ok(Step::Continue);
        }
        self.dispatch_batch(conn, out, sidebar, Vec::new()).await
    }

    /// The actions that carry out `op` in this client.
    fn lua_actions(&self, op: &ClientOp) -> Result<Vec<ResolvedAction>, ApiError> {
        let one = |name: &str| Ok(vec![action(name, &[])]);
        match op {
            ClientOp::Split(d) => {
                // phux splits right or down; a left or up split lands on
                // the same axis.
                let axis = match d {
                    Direction::Left | Direction::Right => "vertical",
                    Direction::Up | Direction::Down => "horizontal",
                };
                Ok(vec![action("split-pane", &[("direction", text(axis))])])
            }
            ClientOp::Focus(d) => Ok(vec![action(
                "focus-direction",
                &[("direction", text(word(*d)))],
            )]),
            ClientOp::FocusNext => one("next-pane"),
            ClientOp::FocusPrevious => one("previous-pane"),
            ClientOp::FocusBlock(block) => self.focus_block(block),
            ClientOp::Zoom(want) => {
                let zoomed = self.mirror.zoomed.is_some();
                Ok(if want.is_some_and(|want| want == zoomed) {
                    Vec::new()
                } else {
                    vec![action("toggle-zoom", &[])]
                })
            }
            ClientOp::Resize { direction, amount } => Ok(vec![action(
                "resize-pane",
                &[
                    ("direction", text(word(*direction))),
                    ("amount", toml::Value::Integer(i64::from(*amount))),
                ],
            )]),
            ClientOp::ClosePane => one("kill-pane"),
            ClientOp::NewTab => one("new-tab"),
            ClientOp::CloseTab => one("close-tab"),
            ClientOp::NextTab => one("next-tab"),
            ClientOp::PreviousTab => one("previous-tab"),
            ClientOp::GotoTab(index) => Ok(vec![select_window(index.saturating_sub(1))]),
            ClientOp::FocusWindow(window) => self.focus_window(window),
            ClientOp::RenameTab => one("rename-tab"),
            ClientOp::NewSession => one("new-session"),
            ClientOp::NextSession => one("next-session"),
            ClientOp::PreviousSession => one("previous-session"),
            ClientOp::SwitchSession => one("session-picker"),
            ClientOp::SelectSession { session_id, .. } => self.select_session(session_id),
            ClientOp::Palette => one("command-palette"),
            ClientOp::Float(float) => Ok(vec![popup(float, phux_lua::shim::install().as_deref())]),
            ClientOp::Move(_)
            | ClientOp::NewLayer(_)
            | ClientOp::RenamePane
            | ClientOp::CloseLayer(_)
            | ClientOp::SendKey(_) => Err(ApiError::unsupported(&format!("{op:?}"))),
            ClientOp::OpenUrl(_) => Err(ApiError::unsupported(
                "opening a URL from the terminal client",
            )),
            ClientOp::Other { name, .. } => Err(ApiError::unsupported(name)),
        }
    }

    /// `focus-pane` for `block:N`, by its window and place in it.
    fn focus_block(&self, block: &str) -> Result<Vec<ResolvedAction>, ApiError> {
        let target = phux_lua::parse_block(block)?;
        for (w, window) in self.mirror.workspace.groups.iter().enumerate() {
            let Some(tree) = window.state.tree.as_ref() else {
                continue;
            };
            if let Some(p) = crate::layout::leaves(tree)
                .iter()
                .position(|leaf| *leaf == target)
            {
                return Ok(vec![action(
                    "focus-pane",
                    &[
                        ("tab", toml::Value::Integer(i64::try_from(w).unwrap_or(0))),
                        ("pane", toml::Value::Integer(i64::try_from(p).unwrap_or(0))),
                    ],
                )]);
            }
        }
        Err(ApiError::not_found(format!(
            "{block} is not in this session"
        )))
    }

    /// `select-tab` for `window:<session>/<group hex>`.
    fn focus_window(&self, window: &str) -> Result<Vec<ResolvedAction>, ApiError> {
        let group = window
            .rsplit_once('/')
            .and_then(|(_, hex)| phux_protocol::ids::parse_hex16(hex))
            .ok_or_else(|| ApiError::bad_request(format!("{window} is not a window id")))?;
        self.mirror
            .workspace
            .groups
            .iter()
            .position(|g| g.id == group)
            .map(|index| vec![select_window(index)])
            .ok_or_else(|| ApiError::not_found(format!("{window} is not in this session")))
    }

    /// `switch-session` to `session:<key or name>`.
    fn select_session(&self, session: &str) -> Result<Vec<ResolvedAction>, ApiError> {
        let wanted = session.strip_prefix("session:").unwrap_or(session);
        let found = self
            .peers
            .sessions
            .iter()
            .find(|s| s.name == wanted || s.key.is_some_and(|key| key.to_string() == wanted));
        let session = found.ok_or_else(|| ApiError::not_found(format!("no session {session}")))?;
        Ok(vec![action(
            "switch-session",
            &[
                ("name", text(&session.name)),
                ("id", toml::Value::Integer(i64::from(session.id.get()))),
            ],
        )])
    }

    /// Focus the pane a Lua call waits on once this client's layout has
    /// it, or give up after [`FOCUS_WAIT`].
    pub(in crate::attach::driver::loop_state) fn retry_lua_focus(&mut self) {
        let Some(pending) = self.lua.focus.take() else {
            return;
        };
        if let Err(error) = self.validate_lua_scope(&pending.scope) {
            let _ = pending.reply.send(Err(error));
            return;
        }
        match self.focus_block(&pending.block) {
            Ok(actions) => {
                self.lua.ops.push(LuaOp {
                    kind: LuaOpKind::Actions(actions),
                    scope: pending.scope,
                    reply: pending.reply,
                });
                self.lua.owner.wake();
            }
            Err(_) if Instant::now() < pending.until => self.lua.focus = Some(pending),
            Err(error) => {
                let _ = pending.reply.send(Err(error));
            }
        }
    }

    /// Put the next held Lua question up once no other question is, and
    /// drop those whose Lua stopped waiting; true when one went up.
    pub(in crate::attach::driver::loop_state) fn raise_lua_question(&mut self) -> bool {
        if self.overlays.asking() {
            return false;
        }
        let now = Instant::now();
        while let Some(held) = self.lua.held.pop_front() {
            if self.validate_lua_scope(&held.scope).is_err() {
                let _ = held.reply.send(Answer::none("stale"));
                continue;
            }
            if held.until > now {
                self.lua.asking_until = Some(held.until);
                self.ask_lua(&held.prompt, held.reply, held.until);
                return true;
            }
        }
        false
    }

    /// Put a Lua question on screen; its answer or dismissal replies.
    fn ask_lua(&mut self, prompt: &Prompt, reply: Sender<Answer>, until: Instant) {
        let question = crate::lua::ask(reply);
        let theme = &self.settings.theme;
        let inner: Box<dyn crate::render::overlay::RenderOverlay> = match prompt {
            Prompt::Input(asked) => Box::new(
                PromptOverlay::new(
                    &asked.title,
                    phux_config::plugin::actions::PLUGIN_ACTION_NAME,
                    "text",
                    asked.value.as_deref().unwrap_or_default(),
                    theme,
                )
                .with_args(crate::lua::answer_args(question))
                .with_placeholder(asked.placeholder.clone().unwrap_or_default())
                .allowing_empty(),
            ),
            Prompt::Pick { text, items, .. } => {
                let rows = items
                    .iter()
                    .map(|item| {
                        let mut row = SelectItem::new(
                            item.title.clone(),
                            crate::lua::answer_action(question, Some(item.id.clone())),
                        );
                        if let Some(more) = item.detail.as_ref().or(item.subtitle.as_ref()) {
                            row = row.secondary(more.clone());
                        }
                        row
                    })
                    .collect();
                Box::new(SelectList::new(text.title.clone(), rows, theme))
            }
        };
        self.overlays.push(Box::new(
            crate::lua::Asking::new(inner, question, until).with_owner(self.lua.owner.token()),
        ));
    }
}

/// Run each op's actions as keys run them, and send each result back once
/// its actions ran; true when one changed the layout.
#[allow(clippy::too_many_arguments)] // The dispatch pipeline's own arguments.
pub(in crate::attach::driver::loop_state) async fn run_ops<W: crate::attach::RenderSink>(
    ops: Vec<LuaOp>,
    out: &mut W,
    conn: &mut Connection,
    focused_resource: &mut Option<phux_protocol::ResourceId>,
    predict: &mut crate::predict::PredictionState,
    panes: &mut std::collections::HashMap<
        phux_protocol::ResourceId,
        crate::attach::pane_state::PaneSlot,
    >,
    ctx: &mut super::DispatchCtx<'_>,
    float: &mut Option<PendingFloat>,
) -> Result<bool, AttachError> {
    let mut layout_changed = false;
    for op in ops {
        let session = ctx
            .peers
            .sessions
            .iter()
            .find(|session| Some(session.id) == ctx.peers.focused_session);
        let admitted = admission::validate(
            &op.scope,
            ctx.lua_owner,
            ctx.plugin_catalog.generation,
            session,
            |pane| ctx.session_members.contains(pane) || panes.contains_key(pane),
        );
        if let Err(error) = admitted {
            let _ = op.reply.send(Err(error));
            continue;
        }
        if *ctx.detach_pending || ctx.switch_request.is_some() || ctx.host_switch_request.is_some()
        {
            let _ = op.reply.send(Err(ApiError::new(
                "stale",
                "Lua caller is leaving this attach",
            )));
            continue;
        }
        let opening = matches!(op.kind, LuaOpKind::Float(_));
        let actions = match op.kind {
            LuaOpKind::Actions(actions) => actions,
            LuaOpKind::Float(action) => match placement::can_open(ctx) {
                Ok(()) => vec![action],
                Err(error) => {
                    let _ = op.reply.send(Err(error));
                    continue;
                }
            },
            LuaOpKind::Move(direction) => {
                let moved =
                    placement::move_pane(&op.scope, focused_resource.as_ref(), direction, ctx);
                layout_changed |= moved.as_ref().is_ok_and(|changed| *changed);
                let _ = op.reply.send(moved.map(|_| Value::Null));
                continue;
            }
            LuaOpKind::CloseLayer(id) => {
                placement::close_layer(id, op.reply, ctx, conn, panes, float).await?;
                continue;
            }
        };
        let ran = super::dispatch_resolved_actions(
            out,
            conn,
            &actions,
            focused_resource,
            predict,
            panes,
            ctx,
        )
        .await;
        placement::answer_actions(&ran, opening, op.reply, ctx, float);
        layout_changed |= ran?;
    }
    Ok(layout_changed)
}

fn select_window(index: usize) -> ResolvedAction {
    action(
        "select-tab",
        &[(
            "index",
            toml::Value::Integer(i64::try_from(index).unwrap_or(0)),
        )],
    )
}

fn lua_notice(line: impl Into<String>) -> Notice {
    Notice::warn(format!("lua: {}", line.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_become_popups_with_their_environment() {
        let float = Float {
            command: vec!["fzf".to_owned(), "--prompt".to_owned(), "a b".to_owned()],
            cwd: Some("/tmp".to_owned()),
            env: vec![("X".to_owned(), "1 2".to_owned())],
            label: None,
            bounds: None,
            focus: true,
            initial_input: None,
        };
        let popup = popup(&float, Some(std::path::Path::new("/s/rex-bin")));
        assert_eq!(popup.action, "popup");
        assert_eq!(
            popup.args["command"].as_str(),
            Some("REX_BIN_DIR=/s/rex-bin X='1 2' exec fzf --prompt 'a b'")
        );
        assert_eq!(popup.args["cwd"].as_str(), Some("/tmp"));
    }
}
