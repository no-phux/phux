//! Which of two builds is the newer.

/// Build metadata distinguishes next commits but cannot order them.
pub(super) fn package(label: &str) -> Option<phux_client_runtime::release::Version> {
    let package = label.split_once('+').map_or(label, |(version, _)| version);
    phux_client_runtime::release::Version::parse(package)
}
