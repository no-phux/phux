//! `ATTACH`, `SPAWN_RESOURCE`, and `MOVE_RESOURCE` handling, plus the per-pane
//! output pumps that publish bootstrap generations and live output.

use futures_util::StreamExt;
use futures_util::stream::FuturesUnordered;
use phux_core::ResourceId;
use phux_protocol::caps::{
    BootstrapLimits, BootstrapProfile, BootstrapStreamProfile, ClientCapabilities,
};
use phux_protocol::ids::{BootstrapId, StreamId};
use phux_protocol::wire::frame::{ErrorCode, FrameKind};
use std::ops::ControlFlow;
use tokio::sync::oneshot;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use tracing::{debug, trace, warn};

use crate::resource::ResourceHandle;
#[cfg(test)]
use crate::runtime::prepare_attach;
use crate::runtime::pump::{self, PumpGeneration};
use crate::state::{AttachSnapshotPane, ClientId, Outbound, SharedState};
use phux_terminal_api::actor::{
    ConsumerAttachRequest, PwdRequest, ResizeRequest, ResizeSender, ResourceOutput, ResyncAudience,
    ResyncTarget, SetDefaultColorsRequest, SnapshotRequest,
};

mod bootstrap;
mod bootstrap_queue;
mod handle;
mod output_pump;
mod output_pump_gap;
mod output_pump_resync;
mod output_pump_screens;
mod pane_capture;
mod prepare;
mod publication;
mod pump_loop;
mod target;

pub(crate) use bootstrap::*;
use bootstrap::{BootstrapStagingBudget, SnapshotGate};
#[cfg(test)]
use bootstrap_queue::GAP_RESYNC_QUEUE_WAIT;
pub(crate) use bootstrap_queue::*;
pub(crate) use handle::*;
pub(crate) use output_pump::*;
use output_pump::{PaneResync, tombstone_reason_for};
use pane_capture::PaneCaptureContext;
use prepare::{AttachStaging, CaptureFailure};
pub(crate) use prepare::{prepare_consumers, release_consumer};
#[cfg(test)]
use publication::release_gates;
use pump_loop::GapCause;
#[cfg(test)]
use pump_loop::next_wait;
pub(crate) use pump_loop::*;
pub(crate) use target::*;

#[cfg(test)]
mod tests;
