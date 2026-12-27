use phux_protocol::wire::frame::SessionLifetime;

mod create;
mod empty;
mod naming;

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) mod workflow_tests;

pub(crate) use create::name_taken;
pub(crate) use create::{committed_session_error, report_create_session_error};
pub(crate) use naming::check_name;
pub(crate) use naming::new_session_name;
pub(crate) use naming::requested_session_name;
pub(crate) use naming::unique_session_name;

/// The lifetime `phux new` asks for: a session someone creates is
/// persistent, named or not, unless `--ephemeral` asks otherwise. An empty
/// session is always persistent, since an ephemeral session is never empty.
pub(crate) const fn session_lifetime(empty: bool, ephemeral: bool) -> SessionLifetime {
    if empty || !ephemeral {
        SessionLifetime::Persistent
    } else {
        SessionLifetime::Ephemeral
    }
}
