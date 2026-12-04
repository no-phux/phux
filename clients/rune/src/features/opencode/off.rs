//! A build without `opencode-view`: no state, no pane, nothing to poll. Each
//! call answers as the window did before the feature existed.

use phux_protocol::ids::ResourceId;
use rune::{Cx, El, Tx, Waker};

use crate::desk::Desk;
use crate::ui::tokens::Tokens;

#[derive(Debug, Default)]
pub(crate) struct OpenCode;

pub(crate) const fn shows(_desk: &Desk, _id: &ResourceId) -> bool {
    false
}

pub(crate) const fn listen(_desk: &mut Desk, _waker: &Waker) {}

pub(crate) const fn poll(_desk: &mut Desk, _clock: f64, _tx: &mut Tx) -> bool {
    false
}

pub(crate) const fn pane(_desk: &Desk, _id: &ResourceId, _t: &Tokens) -> Option<El> {
    None
}

pub(crate) const fn overlays(_desk: &Desk, _t: &Tokens, _cx: &mut Cx<Desk>) {}
