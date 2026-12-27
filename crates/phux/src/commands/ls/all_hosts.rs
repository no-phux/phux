//! `phux ls --all`: probing every registered host and rendering the
//! machine-grouped listing.

/// This machine's short hostname (`mac.local` becomes `mac`), or `local`.
pub(crate) fn local_hostname() -> String {
    phux_config::instance::local_host_name()
}
