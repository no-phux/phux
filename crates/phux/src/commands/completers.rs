//! Values the shell completion offers for one argument: live sessions and
//! panes, registered hosts, configured projects, installed themes.
//!
//! Each is a `fn` the parser tables name (`complete = ...`), generic over
//! the half-parsed arguments it is handed and ignores, run by
//! `phux` itself when the completion script asks. A completer never starts
//! a server, never dials another machine, and answers with nothing rather
//! than an error: Tab must stay fast and quiet.

use std::path::{Path, PathBuf};
use std::time::Duration;

use usage::spec::{Candidate, CompleteCtx};

/// How long Tab waits on the local server before offering nothing.
const DIAL_BUDGET: Duration = Duration::from_millis(300);

/// TARGET values: session names, then pane ids (`@N`) described by their
/// title, read from the local server the line names (`--socket`, else
/// `$PHUX_SOCKET` or the default). Nothing when no server runs there, when
/// it does not answer within [`DIAL_BUDGET`], or when the line dials
/// another machine (`--remote`).
pub(crate) fn targets<P: ?Sized>(_args: &P, ctx: &CompleteCtx<'_>) -> Vec<Candidate<'static>> {
    live(ctx, |_| true)
}

/// SESSION values: the session names of [`targets`], for what takes no pane.
pub(crate) fn sessions<P: ?Sized>(_args: &P, ctx: &CompleteCtx<'_>) -> Vec<Candidate<'static>> {
    live(ctx, |name| !name.starts_with('@'))
}

fn live(ctx: &CompleteCtx<'_>, wanted: fn(&str) -> bool) -> Vec<Candidate<'static>> {
    if ctx
        .words
        .iter()
        .any(|word| word == "--remote" || word.starts_with("--remote="))
    {
        return Vec::new();
    }
    let socket = socket_from(ctx.words).unwrap_or_else(phux_config::socket::default_socket_path);
    target_candidates(&socket, DIAL_BUDGET, wanted)
}

/// The `wanted` ones on `socket`, waiting at most `budget`.
fn target_candidates(
    socket: &Path,
    budget: Duration,
    wanted: fn(&str) -> bool,
) -> Vec<Candidate<'static>> {
    // Liveness is decided by connecting, but a missing file is certainly
    // no server, and skipping the runtime keeps that case instant.
    if !socket.exists() {
        return Vec::new();
    }
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return Vec::new();
    };
    let read = super::verbs::ls::targets(socket);
    // The timer needs the runtime, so the deadline is armed inside it.
    let Ok(Ok(found)) = rt.block_on(async { tokio::time::timeout(budget, read).await }) else {
        return Vec::new();
    };
    let found = found.into_iter();
    found
        .filter(|(value, _)| wanted(value))
        .map(|(value, about)| Candidate::described(value, about))
        .collect()
}

/// The `--socket` the line already names, in either spelling.
fn socket_from(words: &[String]) -> Option<PathBuf> {
    let mut words = words.iter();
    let mut found = None;
    while let Some(word) = words.next() {
        if word == "--" {
            break;
        }
        if word == "--socket" {
            found = words.next().map(PathBuf::from);
        } else if let Some(path) = word.strip_prefix("--socket=") {
            found = Some(PathBuf::from(path));
        }
    }
    found
}

/// HOST values: the registered hosts (`phux host ls`), from config only.
pub(crate) fn hosts<P: ?Sized>(_args: &P, _ctx: &CompleteCtx<'_>) -> Vec<Candidate<'static>> {
    super::remote::load_registry()
        .unwrap_or_default()
        .into_iter()
        .map(|entry| Candidate::described(entry.name, entry.endpoint))
        .collect()
}

/// `[[projects]]` names from the config, described by their checkout. A
/// directory is the other spelling; the shell's file completion is not
/// offered beside these.
pub(crate) fn projects<P: ?Sized>(_args: &P, _ctx: &CompleteCtx<'_>) -> Vec<Candidate<'static>> {
    phux_config::loader::load()
        .map_or_else(|_| Vec::new(), |config| config.projects)
        .into_iter()
        .map(|entry| Candidate::described(entry.name, entry.path.display().to_string()))
        .collect()
}

/// Theme names from the installed and plugin-provided catalog.
pub(crate) fn themes<P: ?Sized>(_args: &P, _ctx: &CompleteCtx<'_>) -> Vec<Candidate<'static>> {
    super::theme::catalog_names()
        .into_iter()
        .map(Candidate::new)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{socket_from, target_candidates};
    use std::time::{Duration, Instant};

    #[test]
    fn the_socket_comes_from_the_line_in_either_spelling() {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            socket_from(&words(&["phux", "--socket", "/a", "kill", ""])),
            Some("/a".into())
        );
        assert_eq!(
            socket_from(&words(&["phux", "kill", "--socket=/b", ""])),
            Some("/b".into())
        );
        assert_eq!(socket_from(&words(&["phux", "kill", ""])), None);
        assert_eq!(
            socket_from(&words(&["phux", "run", "--", "--socket", "/c"])),
            None
        );
    }

    #[test]
    fn no_server_means_no_candidates_and_no_wait() {
        let dir = tempfile::tempdir().expect("temp dir");
        let started = Instant::now();
        assert!(
            target_candidates(
                &dir.path().join("phux.sock"),
                Duration::from_secs(5),
                |_| true
            )
            .is_empty()
        );
        // A socket file nobody listens on is refused at once, not waited on.
        let socket = dir.path().join("dead.sock");
        drop(std::os::unix::net::UnixListener::bind(&socket).expect("bind"));
        assert!(target_candidates(&socket, Duration::from_millis(300), |_| true).is_empty());
        assert!(started.elapsed() < Duration::from_millis(400));
    }
}
