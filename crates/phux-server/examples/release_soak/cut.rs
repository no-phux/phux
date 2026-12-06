//! The attach frame every soak client sends, and the throwaway attach a
//! reconnect first cuts at one bootstrap milestone.

use std::time::Duration;

use phux_protocol::wire::frame::{AttachTarget, FrameKind, ViewportInfo};
use tokio::time::{Instant, timeout_at};

use crate::link::{Link, Transport};
use crate::serve::{HISTORY_LINES, SESSION};

/// Bootstrap milestones a throwaway attach is cut at, in wire order.
pub(crate) const MILESTONES: [&str; 6] = [
    "HELLO_OK",
    "ATTACHED",
    "BOOTSTRAP_BEGIN",
    "BOOTSTRAP_CHUNK",
    "BOOTSTRAP_READY",
    "ATTACH_READY",
];

pub(crate) fn attach_frame() -> FrameKind {
    FrameKind::Attach {
        attach_id: 1,
        target: AttachTarget::ByName(SESSION.to_owned()),
        // One size for every client, so no attach resizes the pane.
        viewport: ViewportInfo::new(200, 60),
        request_scrollback: true,
        scrollback_limit_lines: HISTORY_LINES,
        role_policy: None,
    }
}

/// Dial, attach, and drop the link once `MILESTONES[milestone]` arrives.
pub(crate) async fn cut_at(
    transport: &Transport,
    index: usize,
    milestone: usize,
    within: Duration,
) -> Result<(), String> {
    let mut link = Link::connect(transport).await?;
    link.hello(&format!("phux-soak-cut-{index}")).await?;
    if milestone == 0 {
        return Ok(());
    }
    link.send(&attach_frame()).await?;
    let deadline = Instant::now() + within;
    loop {
        let reached = match timeout_at(deadline, link.recv()).await {
            Err(_) => {
                return Err(format!(
                    "throwaway attach never reached {}",
                    MILESTONES[milestone]
                ));
            }
            Ok(frame) => match frame?.ok_or("closed during throwaway attach")?.1 {
                FrameKind::Attached { .. } => 1,
                FrameKind::BootstrapBegin { .. } => 2,
                FrameKind::BootstrapChunk { .. } => 3,
                FrameKind::BootstrapReady { .. } => 4,
                FrameKind::AttachReady { .. } => 5,
                _ => 0,
            },
        };
        if reached >= milestone {
            return Ok(());
        }
    }
}
