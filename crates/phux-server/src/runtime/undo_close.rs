//! Undo Close (`HOLD_CLOSE`, `REOPEN_CLOSED`): a closed pane, tab or session
//! leaves its session's layout at once, but its processes and scrollback
//! stay for a grace the client chooses, so any client can put it back where
//! it stood. When the grace ends it closes for real through the ordinary
//! close path, which ends the process and drops its buffers; a session through
//! `SESSION_KILL`, unless someone opened a terminal in it since. A pane placed
//! again or moved to another session meanwhile is wanted: its close is off.
//!
//! Closes live in memory. An upgrade carries them ([`carry`]); a server that
//! stops ends every process, so none is left to close.

use std::time::Duration;

use phux_core::arrangement::{Arrangement, EntryRef, Group, LayoutNode, SplitDir};
use phux_core::ids::ResourceId;
use phux_core::{ArrangementOwner, Op, Refusal, Resource, ResourceKey, ResourceKind, SessionKey};
use phux_protocol::ids::ResourceId as WireResourceId;
use phux_protocol::wire::frame::{CloseReason, CommandResult, CommandValue, ErrorCode};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tracing::warn;

use crate::runtime::committed_close::{announce, commit_close, commit_user_close};
use crate::state::org_operation::end_held_session;
use crate::state::{ClientId, CloseAttribution, ServerState, SharedState};

/// The longest grace a client may ask for.
pub(crate) const MAX_GRACE: Duration = Duration::from_secs(600);

/// How long a close the store refused waits before it is tried again.
const RETRY: Duration = Duration::from_secs(5);
/// How often: about three minutes. Past that someone may well be working in
/// the session again, so it stays.
const RETRIES: u32 = 36;

mod across_upgrade;
pub(crate) use across_upgrade::{carry, resume};

/// One close waiting out its grace.
#[derive(Debug, Clone)]
pub(crate) struct HeldClose {
    seq: u64,
    keys: Vec<ResourceKey>,
    session: SessionKey,
    /// The session's groups before the close, to put them back from.
    before: Vec<Group>,
    end_session: bool,
    /// Who asked for this close of a pane or tab, when closing its session
    /// later made it end that too. Undoing the session close brings it back.
    pane_close_by: Option<Closer>,
    /// The held pane that last took input, to make current again.
    recent: Option<ResourceKey>,
    by: Closer,
    /// When its grace ends.
    until: Instant,
}

/// The connection that asked for a close, with who it spoke for then: it may
/// be gone when the wait ends.
#[derive(Debug, Clone)]
struct Closer {
    client: ClientId,
    actor: phux_core::Actor,
}

/// Every close still in its grace, newest last.
#[derive(Debug, Default)]
pub(crate) struct Held {
    next: u64,
    closes: Vec<HeldClose>,
}

impl Held {
    /// Whether `key` left its layout and is waiting to close.
    pub(crate) fn is_away(&self, key: &ResourceKey) -> bool {
        let left_layout = |close: &HeldClose| !close.end_session || close.pane_close_by.is_some();
        (self.closes.iter()).any(|close| left_layout(close) && close.keys.contains(key))
    }

    /// The close of `session` is undone: closes of its panes from before end
    /// only those panes again.
    fn session_stays(&mut self, session: SessionKey) {
        for close in self.closes.iter_mut().filter(|c| c.session == session) {
            if let Some(by) = close.pane_close_by.take() {
                close.by = by;
                close.end_session = false;
            }
        }
    }
}

fn invalid(message: impl Into<String>) -> CommandResult {
    CommandResult::error(ErrorCode::InvalidCommand, message)
}

/// `HOLD_CLOSE`: take `ids` out of their layout now and close them after
/// `grace_ms`; `0` closes them at once.
pub(crate) fn handle_hold(
    state: &SharedState,
    client: ClientId,
    ids: &[WireResourceId],
    grace_ms: u32,
    end_session: bool,
    root_token: &CancellationToken,
) -> CommandResult {
    if grace_ms == 0 {
        return if end_session {
            super::commands::kill::kill_session_panes(state, ids)
        } else {
            super::commands::kill::handle_close_tab_resources(state, ids)
        };
    }
    let grace = Duration::from_millis(u64::from(grace_ms)).min(MAX_GRACE);
    let until = Instant::now() + grace;
    let seq = match state.with_mut(|s| hold(s, client, ids, end_session, until)) {
        Ok(Some(seq)) => seq,
        Ok(None) => return CommandResult::Ok,
        Err(refused) => return refused,
    };
    end_after(state, seq, until, root_token);
    CommandResult::Ok
}

/// Close `seq` for real once `until` has come, unless it was undone.
fn end_after(state: &SharedState, seq: u64, until: Instant, root_token: &CancellationToken) {
    let (state, root_token) = (state.clone(), root_token.clone());
    tokio::task::spawn_local(async move {
        tokio::time::sleep_until(until).await;
        let mut left = RETRIES;
        while let Err(StoreRefused(reason)) = expire(&state, seq, &root_token) {
            if left == 0 {
                give_up(&state, seq, &reason);
                return;
            }
            left -= 1;
            tokio::time::sleep(RETRY).await;
        }
    });
}

/// `REOPEN_CLOSED`: put the closes naming `ids` (none: the newest) back.
pub(crate) fn handle_reopen(state: &SharedState, ids: &[WireResourceId]) -> CommandResult {
    match state.with_mut(|s| reopen(s, ids)) {
        Ok(shown) => CommandResult::OkWith(CommandValue::ResourceId(shown)),
        Err(refused) => refused,
    }
}

/// The store refused the write a close needs; it still waits, and can still be
/// undone. Holds what the store said.
#[derive(Debug)]
struct StoreRefused(String);

/// Close a held close whose grace ran out, unless it was reopened.
fn expire(
    state: &SharedState,
    seq: u64,
    root_token: &CancellationToken,
) -> Result<(), StoreRefused> {
    let Some((held, whole)) = state.with_mut(|s| {
        settle(s);
        let held = s.held_closes_mut().closes.iter().find(|c| c.seq == seq)?;
        let held = held.clone();
        let whole = held.end_session && nothing_joined(s, &held);
        Some((held, whole))
    }) else {
        return Ok(());
    };
    let Closer { client, actor } = &held.by;
    let ended = if whole {
        end_held_session(state, held.session, *client, actor, root_token).map_err(|refusal| {
            let retry = matches!(refusal, Refusal::StoreFailure { .. });
            (refusal.to_string(), retry)
        })
    } else {
        close_panes(state, &held).map_err(|reason| (reason, false))
    };
    match ended {
        Ok(()) => {
            state.with_mut(|s| s.held_closes_mut().closes.retain(|c| c.seq != seq));
            Ok(())
        }
        Err((reason, true)) => Err(StoreRefused(reason)),
        Err((reason, false)) => {
            give_up(state, seq, &reason);
            Ok(())
        }
    }
}

/// Drop a close that can't be carried out and leave what it named open. The
/// caller was told `OK` long ago, so say it here: to the log, and to whoever
/// closed it or is in the session.
fn give_up(state: &SharedState, seq: u64, reason: &str) {
    let Some((name, told)) = state.with_mut(|s| {
        let held = s.held_closes_mut();
        let at = held.closes.iter().position(|c| c.seq == seq)?;
        let close = held.closes.remove(at);
        if close.end_session {
            held.session_stays(close.session);
        }
        let name = s.org().session(&close.session)?.name.clone();
        let session = s.registry().session_id(&close.session);
        let told: Vec<_> = (s.attached().values())
            .filter(|client| client.id == close.by.client || Some(client.session) == session)
            .map(|client| client.tx.clone())
            .collect();
        Some((name, told))
    }) else {
        return;
    };
    warn!(session = %name, %reason, "a close could not be carried out; what it named stays open");
    let message = format!(
        "session {} is still open: a close in it could not be carried out ({reason})",
        phux_protocol::text::quoted(&name)
    );
    tokio::task::spawn_local(async move {
        for mailbox in told {
            super::send_error(&mailbox, ErrorCode::Unavailable, &message).await;
        }
    });
}

/// Whether ending `held`'s session ends no running terminal its close did not
/// name: someone may have opened one there since. The designated Intake
/// session is never deleted, only emptied.
fn nothing_joined(s: &ServerState, held: &HeldClose) -> bool {
    let running = |resource: &Resource| {
        let current = |a: &phux_core::Activation| a.state.is_current();
        resource.kind == ResourceKind::Terminal && resource.activation.as_ref().is_some_and(current)
    };
    held.session != s.org().authority().intake_session()
        && s.org().session(&held.session).is_some_and(|session| {
            (session.members.iter())
                .filter(|key| s.org().resource(key).is_some_and(running))
                .all(|key| held.keys.contains(key))
        })
}

/// Close the held terminals themselves. A closed session's go even from a
/// locked tab, as `SESSION_KILL` would have it.
fn close_panes(state: &SharedState, held: &HeldClose) -> Result<(), String> {
    let committed = state.with_mut(|s| {
        let ids = held.keys.iter().filter_map(|k| s.registry().resource_id(k));
        let ids: Vec<ResourceId> = ids.collect();
        let attribution = CloseAttribution {
            actor: Some(held.by.client),
            operation_id: None,
        };
        if held.end_session {
            let plan = s.plan_close(&ids, CloseReason::Killed);
            Ok(commit_close(s, plan, attribution))
        } else {
            commit_user_close(s, &ids, attribution)
        }
    });
    announce(state, committed.map_err(|refused| format!("{refused:?}"))?);
    Ok(())
}

/// Call off what no longer applies: a pane that left the session, or that a
/// closed pane or tab now shows again somewhere. Closing a session leaves its
/// layout alone, so there a place says nothing.
fn settle(s: &mut ServerState) {
    let mut closes = std::mem::take(&mut s.held_closes_mut().closes);
    closes.retain_mut(|close| {
        let Some(session) = s.org().session(&close.session) else {
            return false;
        };
        let placed = placed(s, close.session);
        close.keys.retain(|key| {
            session.members.contains(key) && (close.end_session || !placed.contains(key))
        });
        close.end_session || !close.keys.is_empty()
    });
    s.held_closes_mut().closes = closes;
}

/// Every resource `session`'s layout shows.
fn placed(s: &ServerState, session: SessionKey) -> Vec<ResourceKey> {
    arrangement(s, session).map_or_else(Vec::new, |a| a.resources())
}

fn make_recent(s: &mut ServerState, session: SessionKey, pane: Option<ResourceKey>) {
    let registry = s.registry_mut();
    let pane = pane.and_then(|key| registry.resource_id(&key));
    if let Some(session) = registry.session_id(&session) {
        let _ = registry.set_recent(session, pane);
    }
}

fn wire_of(s: &ServerState, key: &ResourceKey) -> Option<WireResourceId> {
    let id = s.registry().resource_id(key)?;
    s.idspace.resource_wire(id).cloned()
}

/// The new close's sequence number; `None` when every terminal it names is
/// already held, which adds nothing.
fn hold(
    s: &mut ServerState,
    client: ClientId,
    ids: &[WireResourceId],
    end_session: bool,
    until: Instant,
) -> Result<Option<u64>, CommandResult> {
    settle(s);
    let mut keys = Vec::with_capacity(ids.len());
    let mut session = None;
    for wire in ids {
        let key = (s.idspace.resource_from_wire(wire))
            .filter(|_| wire.local_id().is_some())
            .and_then(|id: ResourceId| s.registry().resource_key(id))
            .ok_or_else(|| super::commands::results::terminal_not_found(wire))?;
        let owner = s.org().resource(&key).map(|r| r.session);
        if session.is_some_and(|s| Some(s) != owner) {
            return Err(invalid("held terminals must share one session"));
        }
        session = owner;
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    let Some(session) = session else {
        return Err(invalid("nothing to close"));
    };
    let before = if end_session {
        Vec::new()
    } else {
        let current = arrangement(s, session);
        let before = current.as_ref().map_or_default(|a| a.groups.clone());
        if let Some(mut pruned) = current {
            let revision = pruned.revision;
            if keys
                .iter()
                .fold(false, |changed, key| pruned.prune(*key) | changed)
            {
                replace(s, session, revision, pruned.groups)?;
            }
        }
        before
    };
    // A command that names only the session must not reach a pane nobody sees.
    let recent = s.org().session(&session).and_then(|r| r.recent);
    let recent = recent.filter(|key| !end_session && keys.contains(key));
    if recent.is_some() {
        make_recent(s, session, None);
    }
    let by = Closer {
        client,
        actor: s.actor_for(client),
    };
    let held = s.held_closes_mut();
    // If a session kill arrives for terminals already held by a pane/tab
    // close, escalate those holds so expiry still ends the session.
    if end_session {
        for existing in &mut held.closes {
            if existing.session == session && existing.keys.iter().any(|k| keys.contains(k)) {
                if !existing.end_session {
                    existing.end_session = true;
                    existing.pane_close_by = Some(existing.by.clone());
                }
                existing.by = by.clone();
            }
        }
    }
    // A terminal already held stays with its first close: that close's
    // layout still shows it and its timer is the one a reopen cancels.
    // Moved to a later close (a second tap on Close, a pane of a closed
    // tab), Undo would reopen it from a layout it was already gone from,
    // and the first close's timer would still end it.
    keys.retain(|key| !held.closes.iter().any(|c| c.keys.contains(key)));
    if keys.is_empty() {
        return Ok(None);
    }
    held.next += 1;
    let seq = held.next;
    held.closes.push(HeldClose {
        seq,
        keys,
        session,
        before,
        end_session,
        pane_close_by: None,
        recent,
        by,
        until,
    });
    Ok(Some(seq))
}

fn reopen(s: &mut ServerState, ids: &[WireResourceId]) -> Result<WireResourceId, CommandResult> {
    let wanted: Vec<ResourceKey> = (ids.iter())
        .filter_map(|wire| s.idspace.resource_from_wire(wire))
        .filter_map(|id| s.registry().resource_key(id))
        .collect();
    settle(s);
    let closes = &mut s.held_closes_mut().closes;
    let mut picked = Vec::new();
    if ids.is_empty() {
        picked.extend(closes.pop());
    } else {
        let (hit, kept) = std::mem::take(closes)
            .into_iter()
            .partition(|c| c.keys.iter().any(|key| wanted.contains(key)));
        *closes = kept;
        picked = hit;
    }
    for close in picked.iter().filter(|close| close.end_session) {
        s.held_closes_mut().session_stays(close.session);
    }
    let mut shown = None;
    // Newest first, so each puts back the layout the next one saw.
    // On a layout-commit error, return remaining holds so they are not orphaned.
    let mut remaining: Vec<HeldClose> = picked.into_iter().rev().collect();
    while let Some(close) = remaining.first() {
        if let Some(current) = arrangement(s, close.session)
            && !close.before.is_empty()
        {
            let placed = current.resources();
            let away = close.keys.iter().filter(|key| !placed.contains(key));
            let away: Vec<_> = away.copied().collect();
            let groups = restore(&current, &close.before, &away);
            if groups != current.groups
                && let Err(err) = replace(s, close.session, current.revision, groups)
            {
                s.held_closes_mut()
                    .closes
                    .extend(remaining.into_iter().rev());
                return Err(err);
            }
        }
        let close = remaining.remove(0);
        let unset = (s.org().session(&close.session)).is_some_and(|r| r.recent.is_none());
        if unset && close.recent.is_some_and(|key| close.keys.contains(&key)) {
            make_recent(s, close.session, close.recent);
        }
        shown = shown.or_else(|| wire_of(s, close.keys.first()?));
    }
    shown.ok_or_else(|| CommandResult::error(ErrorCode::NotFound, "nothing to reopen"))
}

fn arrangement(s: &ServerState, session: SessionKey) -> Option<Arrangement> {
    let key = s.org().session(&session)?.arrangement?;
    s.org().arrangement(&key).cloned()
}

fn replace(
    s: &mut ServerState,
    session: SessionKey,
    expected: phux_core::Revision,
    groups: Vec<Group>,
) -> Result<(), CommandResult> {
    s.commit_system(Op::ArrangementReplace {
        owner: ArrangementOwner::Session(session),
        expected,
        groups,
        slot_tabs: true,
    })
    .map(drop)
    .map_err(|refusal| invalid(format!("layout not changed: {refusal}")))
}

/// Every resource `group` shows, slot tabs included, sorted.
fn shown(group: &Group) -> Vec<ResourceKey> {
    let mut keys: Vec<_> = (group.tree.leaves().into_iter())
        .flat_map(EntryRef::slot_entries)
        .filter_map(EntryRef::resource)
        .collect();
    keys.sort();
    keys
}

/// `groups` keeping only the resources `keep` allows.
fn only(
    template: &Arrangement,
    groups: &[Group],
    keep: impl Fn(&ResourceKey) -> bool,
) -> Vec<Group> {
    let mut kept = Arrangement {
        groups: groups.to_vec(),
        ..template.clone()
    };
    for key in kept.resources() {
        if !keep(&key) {
            kept.prune(key);
        }
    }
    kept.groups
}

/// `current` with `back` put where it stood in `before`: a group whose other
/// panes are unchanged gets its old split back, a group that changed takes
/// them beside what it shows now, and a gone group returns at its old place.
fn restore(current: &Arrangement, before: &[Group], back: &[ResourceKey]) -> Vec<Group> {
    let placed = current.resources();
    let wanted = only(current, before, |key| {
        placed.contains(key) || back.contains(key)
    });
    let mut groups = current.groups.clone();
    for (at, group) in wanted.iter().enumerate() {
        let returning: Vec<_> = (shown(group).into_iter())
            .filter(|key| back.contains(key))
            .collect();
        if returning.is_empty() {
            continue;
        }
        let Some(same) = groups.iter_mut().find(|g| g.id == group.id) else {
            if let Some(alone) = only(current, std::slice::from_ref(group), |key| {
                returning.contains(key)
            })
            .pop()
            {
                groups.insert(at.min(groups.len()), alone);
            }
            continue;
        };
        let others: Vec<_> = (shown(group).into_iter())
            .filter(|key| !returning.contains(key))
            .collect();
        if shown(same) == others {
            same.tree = group.tree.clone();
        } else if let Some(alone) = only(current, std::slice::from_ref(group), |key| {
            returning.contains(key)
        })
        .pop()
        {
            same.tree = LayoutNode::Split {
                dir: SplitDir::Horizontal,
                ratio: 0.5,
                left: Box::new(same.tree.clone()),
                right: Box::new(alone.tree),
            };
        }
    }
    groups
}

#[cfg(test)]
#[path = "undo_close_tests.rs"]
mod tests;
