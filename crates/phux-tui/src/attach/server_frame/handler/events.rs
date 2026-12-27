//! `EVENT` frames: organization changes, terminal control, asks, cwd, and activity.

use phux_protocol::ResourceKind;
use phux_protocol::ids::{ClientId, ResourceId};
use phux_protocol::wire::frame::{
    AgentEvent, ArrangementOwner, ExecState, FrameKind, ResourceLifecycle,
};

use super::closed::session_deleted;
use super::spawned::end_floating;
use super::{FrameCtx, FrameOutcome, KernelRoute, input_authority_notice};
use crate::attach::pane_state::{EarlyExit, ExitMark};
use crate::render::chrome::status_bar::Notice;

/// Dispatch one agent event; most do not affect this client and must not
/// tear down the attach.
pub(super) fn handle_agent_event<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    frame: FrameKind,
    route: &KernelRoute,
) -> FrameOutcome {
    match frame {
        // A live-spawned `AgentSession` under one of our panes: attach its
        // record stream.
        FrameKind::Event {
            terminal: Some(terminal),
            event: AgentEvent::ResourceSpawned { .. },
            ..
        } if route.declared_agent.as_ref() == Some(&terminal) => FrameOutcome {
            attach_panes: vec![terminal],
            chrome_dirty: true,
            ..FrameOutcome::default()
        },
        FrameKind::Event {
            terminal: Some(terminal),
            event:
                AgentEvent::TerminalControl {
                    lifecycle,
                    input_holder,
                    exit_status,
                    ..
                },
            ..
        } => fold_terminal_control(ctx, &terminal, lifecycle, input_holder, exit_status),
        FrameKind::Event {
            terminal: Some(terminal),
            event: event @ AgentEvent::Asked { .. },
            ..
        } => fold_agent_ask(ctx, terminal, event),
        FrameKind::Event {
            terminal: Some(terminal),
            event: AgentEvent::CwdChanged { cwd },
            ..
        } => fold_cwd_changed(ctx, &terminal, cwd),
        FrameKind::Event {
            terminal: Some(terminal),
            event: AgentEvent::CommandFinished { exit_code },
            ..
        } => fold_command_finished(ctx, &terminal, exit_code),
        FrameKind::Event {
            terminal: Some(terminal),
            event: AgentEvent::InputActivity { origin },
            ..
        } => fold_input_activity(ctx, &terminal, origin),
        FrameKind::Event {
            terminal: Some(terminal),
            event: AgentEvent::OpenUrl { id, url },
            ..
        } => FrameOutcome {
            open_url: Some((terminal, id, url)),
            ..FrameOutcome::default()
        },
        // A pane's `phux clipboard`: its OSC 52 write, or its read.
        FrameKind::Event {
            terminal: Some(terminal),
            event: AgentEvent::Clipboard { text: Some(text) },
            ..
        } => FrameOutcome {
            clipboard_writes: vec![(terminal, phux_client_core::engine::ClipboardText(text))],
            ..FrameOutcome::default()
        },
        FrameKind::Event {
            terminal: Some(terminal),
            event: AgentEvent::Clipboard { text: None },
            ..
        } => FrameOutcome {
            clipboard_paste: Some(terminal),
            ..FrameOutcome::default()
        },
        // A document, tree, or surface spawned: its kind names a placeholder
        // leaf before its bootstrap; the inventory refresh brings its name.
        FrameKind::Event {
            terminal: Some(terminal),
            event: AgentEvent::ResourceSpawned { kind, .. },
            ..
        } if kind != ResourceKind::Terminal
            && kind != ResourceKind::AgentSession
            && !ctx.panes.contains_key(&terminal) =>
        {
            let learned = ctx.leaves.note_spawned(&terminal, kind);
            FrameOutcome {
                layout_replaced: learned && ctx.workspace.group_of(&terminal).is_some(),
                members_dirty: true,
                foreign_pane_set_dirty: true,
                ..FrameOutcome::default()
            }
        }
        // Another session's pane set changed (server-wide event subscription).
        FrameKind::Event {
            terminal: Some(terminal),
            event: AgentEvent::ResourceSpawned { .. } | AgentEvent::ResourceClosed { .. },
            ..
        } if !ctx.panes.contains_key(&terminal) && !ctx.holds_stream_of(&terminal) => {
            FrameOutcome {
                foreign_pane_set_dirty: true,
                ..FrameOutcome::default()
            }
        }
        FrameKind::Event { event, .. } => fold_org_event(ctx, &event),
        _ => FrameOutcome::default(),
    }
}

/// An organization event (`docs/organization.md`), matched by record key:
/// renames update the roster, arrangement changes ask for a re-read, and for
/// the attached session deletion detaches (R15), lifetime changes are kept,
/// and membership changes ask for a fresh inventory.
fn fold_org_event<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    event: &AgentEvent,
) -> FrameOutcome {
    let ours = *ctx.session_key;
    match event {
        AgentEvent::SessionRenamed { session, name, .. } => {
            if ours == Some(*session) {
                name.clone_into(ctx.session_name);
            }
            return FrameOutcome {
                session_renamed: Some((*session, name.clone())),
                chrome_dirty: true,
                ..FrameOutcome::default()
            };
        }
        AgentEvent::SessionProjectSet {
            session, project, ..
        } => {
            return FrameOutcome {
                session_project_set: Some((*session, project.clone())),
                chrome_dirty: true,
                ..FrameOutcome::default()
            };
        }
        AgentEvent::ArrangementChanged {
            owner: ArrangementOwner::Session(session),
            ..
        } if ours != Some(*session) => {
            return FrameOutcome {
                peer_arrangement_changed: Some(*session),
                ..FrameOutcome::default()
            };
        }
        // Arrangement reads also carry the durable labels of their members.
        AgentEvent::ResourceRenamed { .. } => {
            return FrameOutcome {
                arrangement_changed: true,
                ..FrameOutcome::default()
            };
        }
        // A relaunch changes no arrangement: the record already names the pane.
        AgentEvent::ActivationChanged {
            resource,
            state: ExecState::Running,
            ..
        } => {
            return FrameOutcome {
                resource_started: Some(*resource),
                ..FrameOutcome::default()
            };
        }
        // A journal gap may have swallowed renames and arrangement changes.
        // A `SOURCE_GAP` is one pane's dropped events, not organization's.
        AgentEvent::JournalGap { .. } => {
            return FrameOutcome {
                organization_resync: true,
                ..FrameOutcome::default()
            };
        }
        _ => {}
    }
    let Some(ours) = ours else {
        return FrameOutcome::default();
    };
    match event {
        AgentEvent::SessionDeleted { session, .. } if *session == ours => {
            session_deleted(*ctx.lifetime)
        }
        AgentEvent::SessionLifetimeChanged {
            session, lifetime, ..
        } if *session == ours => {
            *ctx.lifetime = *lifetime;
            FrameOutcome {
                chrome_dirty: true,
                ..FrameOutcome::default()
            }
        }
        AgentEvent::ArrangementChanged {
            owner: ArrangementOwner::Session(session),
            ..
        } if *session == ours => FrameOutcome {
            arrangement_changed: true,
            ..FrameOutcome::default()
        },
        AgentEvent::MembershipChanged { from, to, .. } if *from == ours || *to == ours => {
            FrameOutcome {
                members_dirty: true,
                ..FrameOutcome::default()
            }
        }
        AgentEvent::ResourceCreated { session, .. }
        | AgentEvent::ResourceRemoved { session, .. }
            if *session == ours =>
        {
            FrameOutcome {
                members_dirty: true,
                ..FrameOutcome::default()
            }
        }
        _ => FrameOutcome::default(),
    }
}

/// Fold a `TerminalControl` broadcast into the slot for the badge.
/// A holder transition on the focused pane raises a notice; the first event
/// a slot sees is the attach-time state and stays silent.
fn fold_terminal_control<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    terminal: &ResourceId,
    lifecycle: ResourceLifecycle,
    input_holder: Option<ClientId>,
    exit_status: Option<i32>,
) -> FrameOutcome {
    let Some(slot) = ctx.panes.get_mut(terminal) else {
        // Can precede the first snapshot; the next event re-states the lease.
        // An exit has no next event, so an overlay's is kept for its reply.
        if matches!(lifecycle, ResourceLifecycle::Exited) && !ctx.pending_floating.is_empty() {
            let mark = ExitMark {
                status: exit_status,
                signal: None,
            };
            ctx.early_exits
                .entry(terminal.clone())
                .or_insert(EarlyExit {
                    mark,
                    closed: false,
                });
        }
        return FrameOutcome::default();
    };
    let initial_state = !slot.control_seen;
    slot.control_seen = true;
    let holder_changed = slot.input_holder != input_holder;
    slot.lifecycle = lifecycle;
    slot.input_holder = input_holder;
    // A retained floating overlay closes with its process, or
    // holds a failure on screen until a key dismisses it.
    if matches!(lifecycle, ResourceLifecycle::Exited) && slot.floating.is_some() {
        let mark = ExitMark {
            status: exit_status,
            signal: None,
        };
        return end_floating(ctx, terminal, mark);
    }
    // The first `Exited` carries the status.
    if matches!(lifecycle, ResourceLifecycle::Exited) && slot.exited.is_none() {
        slot.exited = Some(ExitMark {
            status: exit_status,
            signal: None,
        });
        slot.ran = slot.started.map(|started| started.elapsed());
    }
    let announce =
        holder_changed && !initial_state && ctx.focused_resource.as_ref() == Some(terminal);
    let notices = if announce {
        vec![Notice::info(input_authority_notice(input_holder))]
    } else {
        Vec::new()
    };
    FrameOutcome {
        chrome_dirty: true,
        notices,
        ..FrameOutcome::default()
    }
}

/// An agent waits on a human. Raise the pane's attention flag
/// (cleared by input to the pane); a repeat requests no repaint.
fn fold_agent_ask<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    terminal: ResourceId,
    event: AgentEvent,
) -> FrameOutcome {
    let local = ctx.workspace.group_of(&terminal).is_some();
    let question = match &event {
        AgentEvent::Asked { question, .. } if !question.trim().is_empty() => Some(question.clone()),
        _ => None,
    };
    let Some(slot) = ctx.panes.get_mut(&terminal) else {
        return FrameOutcome {
            foreign_attention: Some(terminal),
            foreign_question: question,
            ..FrameOutcome::default()
        };
    };
    // Asks are coalesced server-side; keep early local asks until the layout
    // arrives and forward peers to the foreign cache.
    let changed = slot.raise_attention();
    if let AgentEvent::Asked {
        id,
        question,
        suggestions,
        ..
    } = event
    {
        slot.ask = Some(phux_client_core::ask::AskMarker {
            id,
            question,
            suggestions: phux_protocol::text::plain_answers(suggestions),
        })
        .filter(|ask| !ask.question.trim().is_empty());
    }
    FrameOutcome {
        chrome_dirty: local && changed,
        foreign_attention: (!local).then_some(terminal),
        foreign_question: question.filter(|_| !local),
        ..FrameOutcome::default()
    }
}

/// A pane's current-questions reply (read when this client starts watching
/// it): a live question lands as its asked event would have.
pub(super) fn current_question_outcome<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    terminal: ResourceId,
    result: phux_protocol::wire::frame::CommandResult,
) -> FrameOutcome {
    use phux_protocol::native_agent::questions::{CurrentQuestion, CurrentQuestions};
    use phux_protocol::wire::frame::{CommandResult, CommandValue};
    let CommandResult::OkWith(CommandValue::Json(json)) = result else {
        return FrameOutcome::default();
    };
    let asked = serde_json::from_str::<CurrentQuestions>(&json)
        .ok()
        .and_then(|current| {
            current
                .questions
                .into_iter()
                .find_map(|question| match question {
                    CurrentQuestion::PtyEvidence {
                        id,
                        question,
                        suggestions,
                        resource,
                        ..
                    } => Some(AgentEvent::Asked {
                        id,
                        question,
                        suggestions,
                        elapsed_seconds: None,
                        resource,
                    }),
                    CurrentQuestion::Provider { .. } => None,
                })
        });
    asked.map_or_else(FrameOutcome::default, |event| {
        fold_agent_ask(ctx, terminal, event)
    })
}

/// The shell changed directory; dirty chrome only when it moved.
fn fold_cwd_changed<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    terminal: &ResourceId,
    cwd: String,
) -> FrameOutcome {
    match ctx.panes.get_mut(terminal) {
        Some(slot) if slot.cwd.as_deref() != Some(cwd.as_str()) => {
            slot.cwd = Some(cwd);
            FrameOutcome {
                chrome_dirty: true,
                ..FrameOutcome::default()
            }
        }
        // Unchanged value, or a pane we have no slot for yet — the
        // next cwd_changed (or the ATTACHED seed) covers it.
        _ => FrameOutcome::default(),
    }
}

/// A peer just sent input. Restart the fading origin badge on the rail.
fn fold_input_activity<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    terminal: &ResourceId,
    origin: String,
) -> FrameOutcome {
    let Some(slot) = ctx.panes.get_mut(terminal) else {
        return FrameOutcome::default();
    };
    slot.note_input_origin(origin, std::time::Instant::now());
    FrameOutcome {
        chrome_dirty: true,
        ..FrameOutcome::default()
    }
}

/// A command finished; record its OSC-133 exit code (`None` included).
fn fold_command_finished<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    terminal: &ResourceId,
    exit_code: Option<i32>,
) -> FrameOutcome {
    match ctx.panes.get_mut(terminal) {
        Some(slot) if slot.last_exit != exit_code => {
            slot.last_exit = exit_code;
            FrameOutcome {
                chrome_dirty: true,
                ..FrameOutcome::default()
            }
        }
        _ => FrameOutcome::default(),
    }
}
