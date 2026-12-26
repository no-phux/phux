//! What a wait reads: a screen that can be read again and again.

use std::time::Duration;

use phux_core::screen::ScreenState;
use phux_protocol::ids::ResourceId;

use super::wake::OutputWake;
use crate::attach::AttachError;
use crate::snapshot::ScreenPollConnection;

/// Something whose screen can be read again and again.
pub trait Screens: Send {
    /// Why a read failed.
    type Error: Send;

    /// The screen now, with this much of its history, and each cell's marks
    /// when they are needed.
    fn read(
        &mut self,
        history: Option<u32>,
        cells: bool,
    ) -> impl Future<Output = Result<ScreenState, Self::Error>> + Send;

    /// Wait about that long before the next read. `changed`: whether the last
    /// one was different from the one before.
    fn pause(&mut self, interval: Duration, changed: bool) -> impl Future<Output = ()> + Send {
        let _ = changed;
        tokio::time::sleep(interval)
    }
}

/// A pane of a 1.x server.
pub(super) struct Polled {
    pub(super) connection: ScreenPollConnection,
    pub(super) wake: Option<OutputWake>,
    pub(super) terminal_id: ResourceId,
}

impl Screens for Polled {
    type Error = AttachError;

    async fn read(
        &mut self,
        history: Option<u32>,
        cells: bool,
    ) -> Result<ScreenState, AttachError> {
        let (id, format) = (
            self.terminal_id.clone(),
            crate::snapshot::SCREEN_FORMAT_NONE,
        );
        self.connection.read(id, history, cells, format).await
    }

    async fn pause(&mut self, interval: Duration, changed: bool) {
        match &self.wake {
            Some(wake) => wake.pause(interval, changed).await,
            None => tokio::time::sleep(interval).await,
        }
    }
}
