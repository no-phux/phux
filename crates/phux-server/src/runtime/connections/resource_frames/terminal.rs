//! Host routing of admitted Terminal stream and input frames.

use phux_protocol::ids::ResourceId as WireResourceId;
use phux_protocol::wire::frame::{ErrorCode, FrameKind};

use super::ResourceFrame;
use super::attached_input_resource;
use crate::runtime::apps::terminal::history::{HistoryPageRequest, serve_history_request};
use crate::runtime::apps::terminal::input_lane::{InputLaneHandle, InputStalled, RoutedInput};
use crate::runtime::commands::terminal::{
    handle_frame_ack, handle_terminal_input, handle_terminal_resize, note_attached_input,
};
use crate::runtime::connections::dispatch::{ConnectionEnding, FrameFlow, direction_invalid};
use crate::state::{ClientId, Line, SharedState};
use phux_terminal_api::TerminalInput;

/// Serve one `INPUT_*`, `RESIZE_TERMINAL`, `FRAME_ACK` or `HISTORY_REQUEST`
/// frame about a Terminal.
pub(super) async fn serve_frame(ctx: ResourceFrame<'_>, frame: FrameKind) -> FrameFlow {
    match frame {
        FrameKind::InputKey { terminal_id, event } => {
            return route_input(ctx, terminal_id, TerminalInput::Key(event)).await;
        }
        FrameKind::InputMouse { terminal_id, event } => {
            return route_input(ctx, terminal_id, TerminalInput::Mouse(event)).await;
        }
        FrameKind::InputFocus { terminal_id, event } => {
            return route_input(ctx, terminal_id, TerminalInput::Focus(event)).await;
        }
        FrameKind::InputPaste { terminal_id, event } => {
            return route_input(ctx, terminal_id, TerminalInput::Paste(event)).await;
        }
        FrameKind::ClipboardReply {
            terminal_id,
            selection,
            text,
        } => {
            let Some(input) = super::clipboard_read::admit(&ctx, &terminal_id, selection, text)
            else {
                return FrameFlow::Continue(());
            };
            return route_input(ctx, terminal_id, input).await;
        }
        // Discarded (docs/protocol.md#terminal-queries): the canonical terminal
        // already answered the query, and a second answer would reach the
        // child as typed input.
        FrameKind::InputTerminalReply { .. } => {}
        FrameKind::ResizeTerminal {
            terminal_id,
            cols,
            rows,
            cell_px,
        } => {
            handle_terminal_resize(
                ctx.state,
                ctx.client_id,
                &terminal_id,
                (cols, rows),
                cell_px,
            );
        }
        FrameKind::FrameAck {
            terminal_id,
            stream_id,
            bootstrap_id,
            seq,
        } => {
            handle_frame_ack(
                ctx.state,
                ctx.client_id,
                &terminal_id,
                stream_id,
                bootstrap_id,
                seq,
            );
        }
        FrameKind::HistoryRequest {
            terminal_id,
            stream_id,
            bootstrap_id,
            cursor,
            max_bytes,
            max_rows,
        } => {
            let Some(selection) = ctx.negotiated else {
                return FrameFlow::Continue(());
            };
            // Terminal-content replies ride the bound stream when one
            // exists (docs/protocol.md#quic-stream-routing); control otherwise.
            let history_tx = ctx.plumbing.sender_for(&terminal_id);
            serve_history_request(
                ctx.state,
                ctx.client_id,
                &history_tx,
                selection,
                HistoryPageRequest {
                    terminal_id,
                    stream_id,
                    bootstrap_id,
                    cursor,
                    max_bytes,
                    max_rows,
                },
            )
            .await;
        }
        other => return direction_invalid(ctx.client_id, &other),
    }
    FrameFlow::Continue(())
}

/// Route one structured input event. A legacy printable key is written at
/// once when nothing is ahead of it. Lane-bound input first takes a
/// pane input credit (ADR-0144), and while the pane is saturated this
/// connection reads no further frame: the event waits rather than being
/// dropped, and the transport pushes back on the sender. A pane that
/// stays saturated past the stall limit refuses the event with an
/// uncorrelated `ERROR(RESOURCE_EXHAUSTED)`.
async fn route_input(
    ctx: ResourceFrame<'_>,
    terminal_id: WireResourceId,
    input: TerminalInput,
) -> FrameFlow {
    phux_perf::echo_hop::record("server_recv");
    let mut parts = ctx
        .lane
        .filter(|_| terminal_id.is_local())
        .map(crate::runtime::apps::ConnectionLane::parts);
    if parts.is_some() && ctx.token.is_cancelled() {
        return FrameFlow::Break(ConnectionEnding::Cancelled);
    }
    let key = matches!(input, TerminalInput::Key(_)) && phux_perf::echo_hop::fast_path_enabled();
    // This needs no credit. Input that holds one is on its way to the PTY,
    // and the inline path refuses while any is; input that waits for one
    // stops this connection's reading, so nothing here can pass it.
    let pool = if key {
        match try_inline_key(ctx.state, ctx.client_id, &terminal_id, &input) {
            Inline::Consumed => {
                if let Some((_, credits)) = &mut parts {
                    credits.drained(&terminal_id);
                }
                return FrameFlow::Continue(());
            }
            Inline::Queue(pool) => pool,
        }
    } else {
        None
    };
    let (lane, credit) = match parts {
        Some((lane, credits)) => {
            let acquired = tokio::select! {
                biased;
                () = ctx.token.cancelled() => {
                    return FrameFlow::Break(ConnectionEnding::Cancelled);
                }
                acquired = credits.acquire_from(pool, ctx.state, &terminal_id) => acquired,
            };
            let Ok(credit) = acquired else {
                crate::runtime::send_error(
                    &ctx.plumbing.out_tx,
                    ErrorCode::ResourceExhausted,
                    &InputStalled::message(&terminal_id),
                )
                .await;
                return FrameFlow::Continue(());
            };
            (Some(lane), credit)
        }
        None => (None, None),
    };
    // The host accounted for view activity before delivery admission. Do not
    // count accepted input a second time after waiting for its lane credit.
    queue_input(ctx.state, lane, ctx.client_id, terminal_id, input, credit).await;
    FrameFlow::Continue(())
}

/// What became of a key offered to the inline write.
enum Inline {
    /// Written, or refused for good.
    Consumed,
    /// It must queue, spending a credit of this pool if the pane was found.
    Queue(Option<phux_terminal_api::actor::InputCreditPool>),
}

/// Write one legacy printable key on the receive task when the PTY writer
/// is idle. Authority, the write and the notes of it share one lock. A key
/// that must queue leaves no note: it may yet be refused for want of room.
fn try_inline_key(
    state: &SharedState,
    client_id: ClientId,
    terminal_id: &WireResourceId,
    input: &TerminalInput,
) -> Inline {
    use phux_terminal_api::actor::TerminalResource as _;
    use phux_terminal_api::input::DirectWrite;
    state.with_mut(|s| {
        let Some((pane, resource)) = attached_input_resource(s, client_id, terminal_id) else {
            return Inline::Queue(None);
        };
        let Ok(handle) = resource.terminal() else {
            return Inline::Queue(None);
        };
        match handle.ordered_input.try_inline(input) {
            DirectWrite::Wrote | DirectWrite::Handled => {
                if let Some(line) = typed_line(input) {
                    s.note_typing(terminal_id, client_id, line);
                }
                note_attached_input(s, client_id, terminal_id, pane, "INPUT_KEY");
                Inline::Consumed
            }
            DirectWrite::Busy => Inline::Queue(Some(handle.ordered_input.credits())),
        }
    })
}

/// Queue one decoded `INPUT_*` event: a local pane id goes to the input lane
/// (ADR-0044) when there is one, spending `credit` (ADR-0144); satellite ids
/// and the no-lane path use the inline [`handle_terminal_input`] with the
/// same gates.
async fn queue_input(
    state: &SharedState,
    input_lane: Option<&InputLaneHandle>,
    client_id: ClientId,
    terminal_id: WireResourceId,
    input: TerminalInput,
    credit: Option<phux_terminal_api::actor::InputCredit>,
) {
    let frame_label = match &input {
        TerminalInput::Key(_) => "INPUT_KEY",
        TerminalInput::Mouse(_) => "INPUT_MOUSE",
        TerminalInput::Focus(_) => "INPUT_FOCUS",
        TerminalInput::Paste(_) => "INPUT_PASTE",
        TerminalInput::ClipboardReply { .. } => "CLIPBOARD_REPLY",
    };
    let lane = input_lane.filter(|_| terminal_id.is_local());
    let ahead = state.with_mut(|s| {
        // Before delivery, so a quiet-gated `APPLY_INPUT` admitted after this
        // key is refused rather than written ahead of it.
        if let Some(line) = typed_line(&input) {
            s.note_typing(&terminal_id, client_id, line);
        }
        // Arm before the send. `pending` is still zero while this key sits
        // in the lane thread; the next printable would otherwise write the
        // PTY ahead of it. `ROUTE_INPUT` and `APPLY_INPUT` arm in the lane
        // admission, so every source for the pane shares this count.
        lane.and_then(|_| crate::runtime::apps::terminal::input_lane::arm_lane(s, &terminal_id))
    });
    let Some(lane) = lane else {
        handle_terminal_input(state, client_id, &terminal_id, input, frame_label);
        return;
    };
    lane.route(
        RoutedInput::attached(client_id, terminal_id, input, frame_label)
            .with_credit(credit)
            .with_lane_ahead(ahead),
    )
    .await;
}

/// What `input` does to the pane's input line, or `None` when it is not
/// typing at all (focus, mouse, a key release).
fn typed_line(input: &TerminalInput) -> Option<Line> {
    use phux_protocol::input::key::{KeyAction, ModSet, PhysicalKey};
    match input {
        TerminalInput::Paste(_) => Some(Line::Opens),
        TerminalInput::Key(key) if key.action != KeyAction::Release => {
            let chord = key.mods & (ModSet::CTRL | ModSet::ALT | ModSet::SUPER);
            let submits = matches!(key.key, PhysicalKey::Enter | PhysicalKey::NumpadEnter)
                && (key.mods & ModSet::SHIFT | chord).is_empty();
            let abandons = key.key == PhysicalKey::C && chord == ModSet::CTRL;
            Some(if submits || abandons {
                Line::Closes
            } else if chord.is_empty() && key.text.is_some() {
                Line::Opens
            } else {
                Line::Keeps
            })
        }
        _ => None,
    }
}
