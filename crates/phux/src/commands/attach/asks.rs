//! What this process asks of the server that it attaches to. An attach is one
//! process, and what was typed holds for every way that it tries.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use phux_protocol::wire::frame::RolePolicy;

static ROLE: OnceLock<RolePolicy> = OnceLock::new();
static LOCKS_SIZE: AtomicBool = AtomicBool::new(false);
static COMPUTER: OnceLock<String> = OnceLock::new();
static PLACE: OnceLock<Place> = OnceLock::new();

/// What in the session has the keyboard first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// `@N`.
    Block(u32),
    /// Which of its tabs, from 0.
    Tab(usize),
}

/// Have the attach begin at `place`. The first call holds.
pub(crate) fn begin_at(place: Place) {
    let _ = PLACE.set(place);
}

pub(crate) fn place() -> Option<Place> {
    PLACE.get().copied()
}

/// Have every attach ask for `role`. The first call holds.
pub(crate) fn set_role(role: RolePolicy) {
    let _ = ROLE.set(role);
}

pub(crate) fn role() -> RolePolicy {
    ROLE.get().copied().unwrap_or_default()
}

/// Whether every attach keeps the size of its view (`--lock-size`).
pub(crate) fn lock_size(locks: bool) {
    LOCKS_SIZE.store(locks, Ordering::Relaxed);
}

pub(crate) fn locks_size() -> bool {
    LOCKS_SIZE.load(Ordering::Relaxed)
}

/// Note the name under which the computer to attach to was added. The first
/// call holds.
pub(crate) fn set_computer(name: &str) {
    let _ = COMPUTER.set(name.to_owned());
}

/// The computer that is attached to. `None` for this one, and for one that was
/// never added.
pub(crate) fn computer() -> Option<&'static str> {
    COMPUTER.get().map(String::as_str)
}
