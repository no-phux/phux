//! A build without `opencode-view`: no state, no pane, nothing to poll. Each
//! call answers as the window did before the feature existed.

use phux_protocol::ids::ResourceId;
use rune::{Cx, El, KeyEvent, Tx, Waker};

use crate::desk::Desk;
use crate::ui::tokens::Tokens;

#[derive(Debug, Default)]
pub(crate) struct OpenCode;

impl OpenCode {
    #[expect(
        clippy::unused_self,
        clippy::needless_pass_by_ref_mut,
        reason = "stub matches opencode-view method signature"
    )]
    pub(crate) const fn expedite_transport(&mut self) -> bool {
        false
    }

    #[expect(
        clippy::unused_self,
        clippy::needless_pass_by_ref_mut,
        reason = "stub matches opencode-view method signature"
    )]
    pub(crate) const fn invalidate_forward(&mut self, _local_port: u16) -> bool {
        false
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NativeField {}

pub(crate) const fn shows(_desk: &Desk, _id: &ResourceId) -> bool {
    false
}

pub(crate) const fn before_poll(_desk: &mut Desk) -> bool {
    false
}

pub(crate) const fn shutdown(_desk: &mut Desk) {}

pub(crate) const fn listen(_desk: &mut Desk, _waker: &Waker) {}

pub(crate) const fn poll(_desk: &mut Desk, _clock: f64, _tx: &mut Tx) -> bool {
    false
}

pub(crate) const fn pane(_desk: &Desk, _id: &ResourceId, _t: &Tokens) -> Option<El> {
    None
}

pub(crate) const fn overlays(_desk: &Desk, _t: &Tokens, _cx: &mut Cx<Desk>) {}

pub(crate) const fn sync_view_env(_desk: &Desk, _reduced_motion: bool, _cx: &Cx<Desk>) {}

pub(crate) const fn set_display_hz(_hz: f64) {}

pub(crate) const fn on_rest(_desk: &Desk) -> bool {
    false
}

pub(crate) const fn owns_keys(_desk: &Desk) -> bool {
    false
}

pub(crate) const fn key(_desk: &mut Desk, _event: &KeyEvent, _tx: &mut Tx) -> bool {
    false
}

pub(crate) const fn launch_action(_desk: &Desk, _t: &Tokens) -> Option<El> {
    None
}

pub(crate) const fn launch_items(_desk: &Desk) -> Vec<crate::palette::Item> {
    Vec::new()
}

pub(crate) const fn launch_run(_desk: &mut Desk, _id: &str, _tx: &mut Tx) -> bool {
    false
}

pub(crate) const fn command_result(
    _desk: &mut Desk,
    _client: &phux_client_runtime::Client,
    _request_id: u32,
    _result: &phux_protocol::wire::frame::CommandResult,
) -> bool {
    false
}
