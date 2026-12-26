//! A computer that the server here has linked (`[[satellites]]`).

use phux_client_runtime::Target;

/// The way to `computer` through the server here, when it has linked it and
/// passes connections on, which a 2.0 server does.
#[cfg(feature = "line2")]
pub(crate) fn linked(computer: &str) -> Option<Target> {
    use phux_config::socket::{default_socket_path, is_line_two};

    let socket = default_socket_path();
    if !is_line_two(&socket) {
        return None;
    }
    let mut machines = crate::commands::satellite::load_registry()
        .ok()?
        .into_iter();
    machines
        .any(|machine| machine.enabled && machine.name == computer)
        .then(|| Target::linked(socket, computer.to_owned()))
}

#[cfg(not(feature = "line2"))]
pub(crate) const fn linked(_computer: &str) -> Option<Target> {
    None
}
