//! `phux version` — the package and protocol versions of this client and of
//! the server it reaches, the facts a bug report needs in one place.
//!
//! The server's protocol comes from `HELLO_OK`, its package version from
//! `phux whoami`'s record. A server too old for that record reports its
//! protocol only. The target resolves as `phux whoami` resolves it, so
//! `--remote HOST` reports that host's server.

/// Build metadata distinguishes next commits but cannot order them.
pub(super) fn package(label: &str) -> Option<phux_client_runtime::release::Version> {
    let package = label.split_once('+').map_or(label, |(version, _)| version);
    phux_client_runtime::release::Version::parse(package)
}

#[cfg(test)]
mod tests {

}
