//! What a Terminal runs. The host stores a [`LaunchCommand`] without looking
//! inside it; every decision about argv, shell, cwd, and `TERM` is here.

/// How a pane's process starts. Opaque to the host.
pub(crate) use phux_terminal_api::launch::LaunchCommand;
