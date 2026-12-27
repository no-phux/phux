//! What a wait reads: a screen that can be read again and again.

use std::time::Duration;

use phux_core::screen::ScreenState;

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
