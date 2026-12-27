//! A relay session's state: subscribers, pending requests, bootstrap flows, and their budgets.

/// The one list of return-leg stream frames and where each keeps its terminal
/// scope; `$as` is `as_ref` or `as_mut` to match the borrow of `$frame`.
macro_rules! stream_frame_scope_of {
    ($frame:expr, $as:ident) => {
        match $frame {
            FrameKind::Event { terminal, .. } => terminal.$as(),
            FrameKind::ResourceOutput { terminal_id, .. }
            | FrameKind::BootstrapBegin { terminal_id, .. }
            | FrameKind::BootstrapChunk { terminal_id, .. }
            | FrameKind::BootstrapReady { terminal_id, .. }
            | FrameKind::HistoryPage { terminal_id, .. }
            | FrameKind::BootstrapTombstone { terminal_id, .. }
            | FrameKind::HistoryTombstone { terminal_id, .. }
            | FrameKind::HistoryRejected { terminal_id, .. } => Some(terminal_id),
            _ => None,
        }
    };
}

/// The generation a return-leg stream frame names; by reference
/// or for rewriting, as `$frame` is borrowed.
macro_rules! stream_frame_generation_of {
    ($frame:expr) => {
        match $frame {
            FrameKind::ResourceOutput {
                stream_id,
                bootstrap_id,
                ..
            }
            | FrameKind::BootstrapBegin {
                stream_id,
                bootstrap_id,
                ..
            }
            | FrameKind::BootstrapChunk {
                stream_id,
                bootstrap_id,
                ..
            }
            | FrameKind::BootstrapReady {
                stream_id,
                bootstrap_id,
                ..
            }
            | FrameKind::HistoryPage {
                stream_id,
                bootstrap_id,
                ..
            }
            | FrameKind::BootstrapTombstone {
                stream_id,
                bootstrap_id,
                ..
            }
            | FrameKind::HistoryTombstone {
                stream_id,
                bootstrap_id,
                ..
            }
            | FrameKind::HistoryRejected {
                stream_id,
                bootstrap_id,
                ..
            } => Some((stream_id, bootstrap_id)),
            _ => None,
        }
    };
}
