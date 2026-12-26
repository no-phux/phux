//! A computer that the server here has linked (`[[satellites]]`).

use phux_client_runtime::Target;

/// The way to `computer` through the server here, when it has linked it and
/// passes connections on, which a 2.0 server does.
#[cfg(feature = "line2")]
pub(crate) fn linked(computer: &str) -> Option<Target> {
    let socket = phux_config::socket::default_socket_path();
    all_linked()
        .iter()
        .any(|name| name == computer)
        .then(|| Target::linked(socket, computer.to_owned()))
}

/// The names of all of them.
#[cfg(feature = "line2")]
pub(crate) fn all_linked() -> Vec<String> {
    use phux_config::socket::{default_socket_path, is_line_two};

    if !is_line_two(&default_socket_path()) {
        return Vec::new();
    }
    crate::commands::satellite::load_registry()
        .unwrap_or_default()
        .into_iter()
        .filter(|machine| machine.enabled)
        .map(|machine| machine.name)
        .collect()
}

#[cfg(not(feature = "line2"))]
pub(crate) const fn linked(_computer: &str) -> Option<Target> {
    None
}

#[cfg(all(feature = "blood-tui", not(feature = "line2")))]
pub(crate) const fn all_linked() -> Vec<String> {
    Vec::new()
}
