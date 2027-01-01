//! Attaching to a computer that [`super::remote_target`] finds or adds.

use std::process::ExitCode;

use super::rec::RecordSpec;
use super::remote::RemoteEntry;
use super::remote_target::{
    Bootstrap, RemoteTarget, Stopped, find_entry, parse_target, promote_direct_route,
    refuse_paused, resolve,
};

/// Everything `phux --remote` was invoked with.
pub(crate) struct RemoteAttach<'a> {
    /// The parsed target.
    pub(crate) target: RemoteTarget,
    /// A session name to request on arrival, overriding the entry's own.
    pub(crate) session: Option<String>,
    /// A pasted `https://phux.sh/connect?...` code (or its
    /// `phux://connect?...` spelling), for the ssh-free cold path.
    pub(crate) code: Option<&'a str>,
    /// Whether a cold target may bootstrap over ssh.
    pub(crate) bootstrap: Bootstrap,
    /// Recording spec for the attach that follows.
    pub(crate) rec: Option<&'a RecordSpec>,
}

/// `phux attach NAME` for a registered `NAME`: the same ladder as
/// `phux --remote NAME`, entered from the entry the registry already
/// resolved.
pub(crate) fn run_registered(
    name: &str,
    entry: &RemoteEntry,
    rec: Option<&RecordSpec>,
) -> ExitCode {
    if let Err(paused) = refuse_paused(entry) {
        crate::output::error_block(paused.lines());
        return ExitCode::FAILURE;
    }
    // A registry name is validated (no sigil, no `/`, no `:`), so it always
    // parses as a bare host; the entry itself is what gets dialed.
    let target = parse_target(name).unwrap_or_else(|_| RemoteTarget {
        user: None,
        host: name.to_owned(),
        port: None,
    });
    let args = RemoteAttach {
        target,
        session: None,
        code: None,
        bootstrap: Bootstrap::Auto,
        rec,
    };
    attach_to(&args, entry, true)
}

/// Resolve a `--remote` target to a registered host and attach to it.
pub(crate) fn run(args: &RemoteAttach<'_>) -> ExitCode {
    let was_registered = args.code.is_none() && find_entry(&args.target).is_some();
    let entry = match resolve(&args.target, args.code, args.bootstrap) {
        Ok(entry) => entry,
        Err(err) => {
            crate::output::error_block(err.report.lines());
            return ExitCode::from(err.exit);
        }
    };
    if was_registered {
        return attach_to(args, &entry, args.bootstrap == Bootstrap::Auto);
    }
    // A pasted code registers its `wss://` url with the link's QUIC route
    // beside it; move onto QUIC now if it answers. The ssh rung already
    // tried its direct routes.
    let entry = if args.code.is_some() {
        promote_direct_route(entry)
    } else {
        entry
    };
    // Just paired, so the dial is the proof.
    attach_to(args, &entry, false)
}

/// Attach by the way that every verb takes. A typed `:PORT` goes along. Its
/// server is started over ssh if it is stopped and `may_start`.
fn attach_to(args: &RemoteAttach<'_>, entry: &RemoteEntry, may_start: bool) -> ExitCode {
    let name = &entry.name;
    let computer = (args.target.port).map_or_else(|| name.clone(), |port| format!("{name}:{port}"));
    let session = args.session.clone().or_else(|| entry.session.clone());
    let stopped = may_start.then(|| Stopped::new(&args.target, entry));
    crate::commands::verbs::attach_there(&computer, session, stopped.as_ref(), args.rec)
}
