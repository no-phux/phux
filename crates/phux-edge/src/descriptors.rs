//! How many files and connections this process may have open.

/// Raise this process's open-descriptor soft limit as far as the hard limit
/// allows, returning the new soft limit when it was raised.
///
/// A server started by a GUI app inherits launchd's soft limit of 256 on
/// macOS, which a few dozen panes exhaust: a PTY master costs three
/// descriptors (master, reader, writer) and a graceful upgrade duplicates each
/// one more, so new panes fail with `dup of fd 255 failed` and the upgrade
/// handoff with a half PTY pair. Where the hard limit is unlimited (macOS) the
/// kernel still refuses an unlimited soft limit, so a finite ceiling is tried
/// instead.
#[must_use]
pub fn raise_descriptor_limit() -> Option<u64> {
    use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

    let Rlimit { current, maximum } = getrlimit(Resource::Nofile);
    [maximum, Some(1 << 20), Some(10_240)]
        .into_iter()
        .flatten()
        .find(|&want| {
            current.is_some_and(|have| want > have)
                && setrlimit(
                    Resource::Nofile,
                    Rlimit {
                        current: Some(want),
                        maximum,
                    },
                )
                .is_ok()
        })
}
