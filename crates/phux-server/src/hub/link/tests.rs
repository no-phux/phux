use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use super::*;
use phux_protocol::Version;

mod newer_satellite;
mod planning;
mod restarted;
mod supervisor;
mod transports;
mod write_bounds;

use planning::entry;
use supervisor::host;
use write_bounds::{ScriptConn, ScriptTransport};

/// Run `body` on a fresh `LocalSet`; the supervisor spawns locally.
async fn on_local(body: impl std::future::Future<Output = ()>) {
    tokio::task::LocalSet::new().run_until(body).await;
}
