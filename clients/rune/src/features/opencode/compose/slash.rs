//! Slash commands for the OpenCode composer: parsing, server + built-in command
//! catalog, keyboard/touch popover (`session_view::popover::composer_popup`),
//! and dispatch (`/compact`, `/rename`, `/new`, `/model`, `/agent`, `/reload`,
//! `/stop`, and any server-advertised `/api/command` entry).

use opencode_kit::client::Write;
use opencode_kit::model::{Attachment, Delivery};
use opencode_kit::prompt::Prompt;
use rune::{Key, KeyEvent, TextEdit, Tx};
use serde_json::Value;
use session_view::TimelineHost as _;
use session_view::composer::ComposerHost as _;
use session_view::composer::history::Entry as HistoryEntry;
use session_view::dock;
use session_view::pickers::{Kind, PickerHost as _};

use super::{Outgoing, attach, lane, writable_front};
use crate::desk::Desk;
use crate::features::opencode::live::ReceiptLane;

mod view;
pub(in crate::features::opencode) use view::layer;

/// One server-advertised slash command from `GET /api/command`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::features::opencode) struct ServerCommand {
    pub name: String,
    pub description: String,
}

/// One row shown in the `/` slash command popover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Item {
    pub id: String,
    pub name: String,
    pub description: String,
    pub builtin: Option<&'static str>,
    pub args: bool,
}

/// An in-flight server `/command` execution (`POST /api/session/:id/command`),
/// tracked separately from `Outgoing::Sending` so long-running commands never
/// block subsequent prompts while still restoring the draft on failure.
#[derive(Clone, Debug)]
pub(in crate::features::opencode) struct RunningCommand {
    pub session: String,
    pub lane: ReceiptLane,
    pub text: String,
    pub files: Vec<Attachment>,
}

/// Inline `/` popover UI state.
#[derive(Default, Debug)]
pub(in crate::features::opencode) struct Slash {
    /// Highlighted row id (`item.id`), reset when the query or list changes.
    active: Option<String>,
    /// Exact composer draft for which the user dismissed the popover with Escape.
    dismissed: Option<String>,
}

impl Slash {
    pub(super) fn reset(&mut self) {
        self.active = None;
        self.dismissed = None;
    }

    pub(super) fn on_edit(&mut self, draft: &str) {
        if self.dismissed.as_deref() != Some(draft) {
            self.dismissed = None;
        }
    }
}

/// Parse `GET /api/command`'s array into [`ServerCommand`] entries.
pub(in crate::features::opencode) fn parse_catalog(value: &Value) -> Vec<ServerCommand> {
    let Some(items) = value.as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|entry| {
            let name = entry.get("name")?.as_str()?.trim();
            if name.is_empty() {
                return None;
            }
            let description = entry
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default();
            Some(ServerCommand {
                name: name.to_owned(),
                description: rune::text::collapse_whitespace(description).into_owned(),
            })
        })
        .collect()
}

/// Parse a leading `/name args` slash command. Paths like `/usr/bin/env`
/// (containing another `/` in the first token) return `None`.
pub(super) fn parse(text: &str) -> Option<(&str, &str)> {
    let rest = text.trim().strip_prefix('/')?;
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let name = &rest[..end];
    if name.is_empty() || name.contains('/') {
        return None;
    }
    Some((name, rest[end..].trim()))
}

/// The active inline `/` query when the popover should be open for `desk`.
pub(super) fn query(desk: &Desk) -> Option<&str> {
    writable_front(desk)?;
    if dock::shown(desk).is_some() || desk.pickers().open().is_some() {
        return None;
    }
    let edit = desk.composer_edit();
    if !edit.focused || edit.is_composing() {
        return None;
    }
    let text = edit.text.as_str();
    let rest = text.strip_prefix('/')?;
    if rest.chars().any(char::is_whitespace) || rest.contains('/') {
        return None;
    }
    if desk.features.opencode.compose.slash.dismissed.as_deref() == Some(text) {
        return None;
    }
    Some(rest)
}

pub(in crate::features::opencode) fn is_open(desk: &Desk) -> bool {
    query(desk).is_some()
}

/// All slash commands available right now: server commands first, then
/// non-shadowed built-ins.
fn all_items(desk: &Desk) -> Vec<Item> {
    let server = desk.features.opencode.compose.picks.commands();
    let mut out: Vec<Item> = server
        .iter()
        .map(|cmd| Item {
            id: cmd.name.clone(),
            name: cmd.name.clone(),
            description: cmd.description.clone(),
            builtin: None,
            args: false,
        })
        .collect();
    let phone = desk.phone.is_some();
    let busy = desk.composer_busy();
    let builtins: [(&'static str, &'static str, bool, bool); 7] = [
        ("compact", "Compact the conversation history", false, true),
        (
            "rename",
            "Rename this session, or generate a new title",
            true,
            true,
        ),
        ("new", "Start a new OpenCode session", false, true),
        ("model", "Choose model", false, !phone),
        ("agent", "Choose agent", false, !phone),
        ("reload", "Reload OpenCode configuration", false, true),
        ("stop", "Stop the current response", false, busy),
    ];
    for (name, description, args, available) in builtins {
        if !available || server.iter().any(|c| c.name == name) {
            continue;
        }
        out.push(Item {
            id: format!("builtin.{name}"),
            name: name.to_owned(),
            description: description.to_owned(),
            builtin: Some(name),
            args,
        });
    }
    out
}

fn score(item: &Item, query_lower: &str) -> Option<u8> {
    let name = item.name.to_ascii_lowercase();
    if name == query_lower {
        return Some(0);
    }
    if name.starts_with(query_lower) {
        return Some(1);
    }
    if name.contains(query_lower) {
        return Some(2);
    }
    if is_subsequence(&name, query_lower) {
        return Some(3);
    }
    if item.description.to_ascii_lowercase().contains(query_lower) {
        return Some(4);
    }
    None
}

fn is_subsequence(haystack: &str, needle: &str) -> bool {
    let mut chars = haystack.chars();
    for target in needle.chars() {
        if !chars.any(|c| c == target) {
            return false;
        }
    }
    true
}

/// Filtered and ranked items for the currently open `/` popover.
pub(super) fn items(desk: &Desk) -> Vec<Item> {
    let Some(q) = query(desk) else {
        return Vec::new();
    };
    let all = all_items(desk);
    if q.is_empty() {
        return all;
    }
    let q_lower = q.to_ascii_lowercase();
    let mut ranked: Vec<(u8, usize, Item)> = all
        .into_iter()
        .enumerate()
        .filter_map(|(index, item)| score(&item, &q_lower).map(|rank| (rank, index, item)))
        .collect();
    ranked.sort_by_key(|(rank, index, _)| (*rank, *index));
    ranked.into_iter().map(|(_, _, item)| item).collect()
}

/// Currently highlighted item id inside the open popover.
fn active_id(desk: &Desk, list: &[Item]) -> Option<String> {
    let wanted = desk.features.opencode.compose.slash.active.as_deref();
    if let Some(id) = wanted
        && list.iter().any(|item| item.id == id)
    {
        return Some(id.to_owned());
    }
    list.first().map(|item| item.id.clone())
}

/// Row element key of the highlighted slash option, for `composer_active_option`.
pub(super) fn active_option_key(desk: &Desk) -> Option<String> {
    let list = items(desk);
    let id = active_id(desk, &list)?;
    Some(format!("slash-{id}"))
}

fn clear_draft(desk: &mut Desk) {
    let edit = desk.composer_edit_mut();
    let focused = edit.focused;
    *edit = TextEdit::default();
    edit.focused = focused;
    desk.features.opencode.compose.slash.reset();
}

fn fill_command(desk: &mut Desk, name: &str) {
    let text = format!("/{name} ");
    let edit = desk.composer_edit_mut();
    let focused = edit.focused;
    *edit = TextEdit::new(&text);
    edit.focused = focused;
    desk.features.opencode.compose.slash.reset();
}

/// Handle navigation, completion, and dismissal keys while the `/` popover is open.
pub(in crate::features::opencode) fn on_key(desk: &mut Desk, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(q) = query(desk).map(str::to_owned) else {
        return false;
    };
    let m = ev.mods;
    if ev.key == Key::Escape {
        let draft = desk.composer_edit().text.clone();
        let slash = &mut desk.features.opencode.compose.slash;
        slash.dismissed = Some(draft);
        slash.active = None;
        return true;
    }
    let down = ev.key == Key::Down || (m.ctrl && matches!(&ev.key, Key::Text(t) if t == "n"));
    let up = ev.key == Key::Up || (m.ctrl && matches!(&ev.key, Key::Text(t) if t == "p"));
    if down || up {
        let list = items(desk);
        if list.is_empty() {
            return true;
        }
        let current = active_id(desk, &list)
            .and_then(|id| list.iter().position(|item| item.id == id))
            .unwrap_or(0);
        let next = if down {
            (current + 1) % list.len()
        } else {
            (current + list.len() - 1) % list.len()
        };
        desk.features.opencode.compose.slash.active = Some(list[next].id.clone());
        return true;
    }
    if ev.key == Key::Tab && !m.ctrl && !m.alt && !m.cmd {
        let list = items(desk);
        if let Some(id) = active_id(desk, &list)
            && let Some(item) = list.into_iter().find(|i| i.id == id)
        {
            fill_command(desk, &item.name);
        }
        return true;
    }
    if desk.phone.is_none()
        && ev.key == Key::Enter
        && !m.shift
        && !m.ctrl
        && !m.alt
        && !m.cmd
        && !tx.key_repeat()
    {
        let list = items(desk);
        let Some(id) = active_id(desk, &list) else {
            return false;
        };
        let Some(item) = list.into_iter().find(|i| i.id == id) else {
            return false;
        };
        if item.builtin.is_some() && !item.args {
            pick_item(desk, &item, tx);
            return true;
        }
        if !q.is_empty() && q.eq_ignore_ascii_case(&item.name) {
            desk.features.opencode.compose.slash.reset();
            let raw = format!("/{}", item.name);
            if let Some(session) = desk.features.opencode.active.clone()
                && try_dispatch(desk, &session, &raw, tx)
            {
                return true;
            }
        }
        fill_command(desk, &item.name);
        return true;
    }
    false
}

/// Apply a clicked/tapped popover row (`id`).
pub(super) fn pick_by_id(desk: &mut Desk, id: &str, tx: &mut Tx) {
    let list = all_items(desk);
    let Some(item) = list.into_iter().find(|i| i.id == id) else {
        return;
    };
    pick_item(desk, &item, tx);
}

fn pick_item(desk: &mut Desk, item: &Item, tx: &mut Tx) {
    if let Some(builtin) = item.builtin.filter(|_| !item.args) {
        if let Some(session) = desk.features.opencode.active.clone() {
            let entry = HistoryEntry::of(&TextEdit::new(format!("/{}", item.name)));
            desk.features
                .opencode
                .compose
                .attached
                .history
                .add(entry, false);
            clear_draft(desk);
            run_builtin(desk, &session, builtin, "", tx);
        }
        return;
    }
    fill_command(desk, &item.name);
    desk.composer_edit_mut().focused = true;
    tx.focus("prompt", false);
}

/// Try to dispatch `raw_text` as a server or built-in slash command.
/// Returns `true` if handled (draft cleared or error recorded), `false` to
/// send `raw_text` as an ordinary prompt.
pub(super) fn try_dispatch(desk: &mut Desk, session: &str, raw_text: &str, tx: &mut Tx) -> bool {
    let Some((name, args)) = parse(raw_text) else {
        return false;
    };
    let is_server = desk
        .features
        .opencode
        .compose
        .picks
        .commands()
        .iter()
        .any(|c| c.name == name);
    if is_server {
        return dispatch_server_command(desk, session, raw_text, name, args, tx);
    }
    let matched_builtin = match name {
        "compact" | "new" | "model" | "agent" | "reload" | "stop" if args.is_empty() => Some(name),
        "rename" => Some("rename"),
        _ => None,
    };
    let Some(builtin) = matched_builtin else {
        return false;
    };
    let entry = HistoryEntry::of(&TextEdit::new(raw_text));
    desk.features
        .opencode
        .compose
        .attached
        .history
        .add(entry, false);
    clear_draft(desk);
    run_builtin(desk, session, builtin, args, tx);
    true
}

fn dispatch_server_command(
    desk: &mut Desk,
    session: &str,
    raw_text: &str,
    name: &str,
    args: &str,
    tx: &mut Tx,
) -> bool {
    let Some((_, _, receipt_lane)) = lane(desk) else {
        return false;
    };
    let busy = desk.is_session_live(session);
    let id = opencode_kit::client::message_id();
    let (agent, model) = desk.picked_choice();
    let Some((files, kept)) = attach::take(desk, session, model.as_ref()) else {
        return true;
    };
    let prompt = Prompt {
        id: Some(id.clone()),
        text: args.to_owned(),
        files,
        delivery: busy.then_some(Delivery::Steer),
        command: Some(name.to_owned()),
        agent,
        model,
        ..Prompt::default()
    };
    let choice = (prompt.agent.clone(), prompt.model.clone());
    let went = lane(desk).is_some_and(|(_, lane, _)| {
        lane.send(Write::Send {
            session: session.to_owned(),
            prompt,
        })
        .is_ok()
    });
    let compose = &mut desk.features.opencode.compose;
    compose.note.remove(session);
    compose.status.remove(session);
    compose.unconfirmed.remove(session);
    if !went {
        compose.attached.restore(session, kept, Vec::new());
        let why =
            "Not sent: the connection to OpenCode closed. Your command is still in the field."
                .to_owned();
        compose
            .outgoing
            .insert(session.to_owned(), Outgoing::Failed { why });
        return true;
    }
    compose
        .picks
        .send(&id, session, choice.0.as_deref(), choice.1.as_ref());
    compose.running_commands.insert(
        id,
        RunningCommand {
            session: session.to_owned(),
            lane: receipt_lane,
            text: raw_text.to_owned(),
            files: kept,
        },
    );
    compose
        .attached
        .history
        .add(HistoryEntry::of(&TextEdit::new(raw_text)), false);
    compose
        .status
        .insert(session.to_owned(), format!("Running /{name}…"));
    if desk.smooth_timeline() && !desk.reduced_motion() {
        tx.animated();
        tx.motion(session_view::roll::SLIDE);
        tx.follow_edge();
    } else {
        tx.instant();
    }
    clear_draft(desk);
    true
}

fn run_builtin(desk: &mut Desk, session: &str, builtin: &str, args: &str, tx: &mut Tx) {
    {
        let compose = &mut desk.features.opencode.compose;
        compose.note.remove(session);
        compose.status.remove(session);
    }
    match builtin {
        "compact" => run_compact(desk, session),
        "rename" => run_rename(desk, session, args),
        "reload" => run_reload(desk, session),
        "new" => {
            if !super::super::launch_run(desk, "opencode:new", tx) {
                desk.features.opencode.compose.note.insert(
                    session.to_owned(),
                    "New OpenCode session isn't available on this connection.".to_owned(),
                );
            }
        }
        "model" => {
            if desk.phone.is_none() {
                desk.open_picker(Kind::Model);
            } else {
                desk.features.opencode.compose.status.insert(
                    session.to_owned(),
                    "Model switching is available on desktop.".to_owned(),
                );
            }
        }
        "agent" => {
            if desk.phone.is_none() {
                desk.open_picker(Kind::Agent);
            } else {
                desk.features.opencode.compose.status.insert(
                    session.to_owned(),
                    "Agent switching is available on desktop.".to_owned(),
                );
            }
        }
        "stop" => {
            if desk.composer_busy() {
                desk.composer_stop(tx);
            } else {
                desk.features
                    .opencode
                    .compose
                    .status
                    .insert(session.to_owned(), "Nothing is running.".to_owned());
            }
        }
        _ => {}
    }
}

fn run_compact(desk: &mut Desk, session: &str) {
    let id = opencode_kit::client::message_id();
    let (_, model) = desk.picked_choice();
    let went = lane(desk).is_some_and(|(_, lane, _)| {
        lane.send(Write::Compact {
            session: session.to_owned(),
            id,
            model,
        })
        .is_ok()
    });
    let compose = &mut desk.features.opencode.compose;
    if went {
        compose
            .status
            .insert(session.to_owned(), "Compacting session…".to_owned());
    } else {
        compose.note.insert(
            session.to_owned(),
            "Couldn't compact: the connection to OpenCode closed.".to_owned(),
        );
    }
}

fn run_rename(desk: &mut Desk, session: &str, title: &str) {
    let went = lane(desk).is_some_and(|(_, lane, _)| {
        lane.send(Write::Rename {
            session: session.to_owned(),
            title: title.to_owned(),
        })
        .is_ok()
    });
    let compose = &mut desk.features.opencode.compose;
    if went {
        let msg = if title.is_empty() {
            "Generating title…"
        } else {
            "Renaming session…"
        };
        compose.status.insert(session.to_owned(), msg.to_owned());
    } else {
        compose.note.insert(
            session.to_owned(),
            "Couldn't rename: the connection to OpenCode closed.".to_owned(),
        );
    }
}

fn run_reload(desk: &mut Desk, session: &str) {
    let went = lane(desk).is_some_and(|(_, lane, _)| lane.send(Write::Reload).is_ok());
    let compose = &mut desk.features.opencode.compose;
    if went {
        compose
            .status
            .insert(session.to_owned(), "Reloading configuration…".to_owned());
    } else {
        compose.note.insert(
            session.to_owned(),
            "Couldn't reload: the connection to OpenCode closed.".to_owned(),
        );
    }
}
