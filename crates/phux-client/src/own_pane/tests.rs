use phux_core::process::{ExitOutcome, ProcessExit, ProcessIdentity, TerminalProcessState};

use phux_resource::proc_query::Ancestry;
use serde_json::{Value, json};

use super::check::{Found, Pane, Seen, elsewhere, pane_process};
use super::*;
use crate::attach::AttachError;
use crate::contract::codes;

fn own(pids: &[i32]) -> Ancestry {
    Ancestry {
        pids: pids.to_vec(),
        complete: true,
    }
}

fn seen(server: i32, child: Option<i32>, exit: Option<ProcessExit>) -> Seen {
    let child = child.map(|pid| ProcessIdentity {
        pid,
        start_ms: None,
    });
    Seen {
        server: Some(server),
        pane: Pane::Known(Some(Box::new(TerminalProcessState {
            child,
            exit,
            ..Default::default()
        }))),
        hidden: false,
        says: None,
    }
}

fn doubted(certainty: Certainty, hook: bool) -> OwnPane {
    OwnPane::Doubted(Doubt {
        claimed: "@5".to_owned(),
        id: Some(5),
        certainty,
        reason: "it left".to_owned(),
        hook,
    })
}

#[test]
fn a_pane_of_another_server_is_no_claim_here() -> std::io::Result<()> {
    let dir = tempfile::TempDir::new()?;
    let a = dir.path().join("a.sock");
    let b = dir.path().join("b.sock");
    std::fs::write(&a, b"")?;
    let link = dir.path().join("a-link.sock");
    std::os::unix::fs::symlink(&a, &link)?;
    for own in [Some(&*a), Some(&*link), Some(Path::new("")), None] {
        assert_eq!(claim(Some("5"), own, &a), Some("5"), "{own:?}");
    }
    assert_eq!(claim(Some("5"), Some(&a), &b), None);
    assert_eq!(claim(Some(""), Some(&a), &a), None);
    assert_eq!(claim(None, Some(&a), &a), None);
    Ok(())
}

#[test]
fn a_tmux_client_counts_only_for_a_process_still_in_its_tmux_pane() {
    let shown = |listed: &str, pids: &[i32]| tmux::shown_by(listed, &own(pids));
    assert_eq!(shown("40\n7\n8\n", &[90, 40]), [7, 8]);
    assert!(shown("40\n7\n", &[90, 41]).is_empty());
    assert!(shown("40\n", &[40]).is_empty() && shown("", &[40]).is_empty());
    assert_eq!(tmux::server("/tmp/tmux-501/a,b,312,0"), Some(312));
    assert_eq!(tmux::server("/none"), None);
}

/// The case that started this: Pi Roam's server, started in a pane, runs
/// under init in its own session, and its agents under it. The same on every
/// platform: the pids are all the rule sees.
#[test]
fn a_daemon_and_its_children_are_not_the_pane_that_started_it() {
    let root = pane_process(Ok(seen(9, Some(40), None)), 5, false);
    assert_eq!(root, Ok(40));
    // A shell under a tool runner under the daemon 52.
    for pids in [&[68, 72, 52, 68][..], &[52, 52]] {
        let daemon = own(pids);
        assert!(!daemon.pids.contains(&40));
        assert!(matches!(elsewhere(&daemon, false), Found::Not(_)));
    }
    // A descendant, in its own session or not; an orphan in the pane's.
    for pids in [&[68, 72, 40, 9, 68][..], &[68, 40, 9, 40], &[68, 40]] {
        assert!(own(pids).pids.contains(&40), "{pids:?}");
    }
    assert_eq!(elsewhere(&own(&[52, 52]), true), Found::Here);
}

/// Only an answer disproves the claim. Everything else leaves it open.
#[test]
fn what_could_not_be_checked_is_not_disproved() {
    let unknown = |seen: Result<Seen, AttachError>, says: &str| {
        let found = pane_process(seen, 5, false);
        assert!(
            matches!(&found, Err(Found::Unknown(why)) if why.contains(says)),
            "{says}: {found:?}"
        );
    };
    unknown(Ok(seen(9, None, None)), "does not say");
    let unsaid = Seen {
        server: Some(9),
        pane: Pane::Known(None),
        hidden: false,
        says: None,
    };
    unknown(Ok(unsaid), "does not say");
    unknown(Err(AttachError::Disconnected), "did not say");
    let cut_short = Ancestry {
        pids: vec![68, 72, 68],
        complete: false,
    };
    assert!(matches!(elsewhere(&cut_short, false), Found::Unknown(_)));

    let ended = ProcessExit::observed(ExitOutcome::exited(0), None);
    let gone = Seen {
        server: Some(9),
        pane: Pane::Gone,
        hidden: false,
        says: None,
    };
    for seen in [gone, seen(9, Some(40), Some(ended))] {
        assert!(matches!(
            pane_process(Ok(seen), 5, false),
            Err(Found::Not(_))
        ));
    }
}

/// Linux shows a sandboxed shell a server pid of 0. The server sees the
/// shell all the same, so what it says settles it; one that does not say
/// leaves the pane at its word.
#[test]
fn a_hidden_pane_is_what_its_server_says_else_taken_at_its_word() {
    let found = |says: Option<Value>, in_tmux| {
        let seen = Seen {
            hidden: true,
            says,
            ..seen(0, Some(40), None)
        };
        pane_process(Ok(seen), 5, in_tmux)
    };
    assert_eq!(found(Some(json!("@5")), false), Err(Found::Here));
    for elsewhere in [json!("@7"), json!(null)] {
        let found = found(Some(elsewhere), false);
        assert!(matches!(found, Err(Found::Not(_))), "{found:?}");
    }
    // The server cannot look into tmux, and an older one does not say.
    assert_eq!(found(Some(json!(null)), true), Err(Found::Hidden));
    assert_eq!(found(None, false), Err(Found::Hidden));
}

#[test]
fn an_absent_server_leaves_the_pane_unknown_without_a_wait() -> std::io::Result<()> {
    let started = std::time::Instant::now();
    let dir = tempfile::tempdir()?;
    let own = check::run(&dir.path().join("none.sock"), 5);
    assert!(matches!(&own, OwnPane::Doubted(doubt) if doubt.certainty == Certainty::Unknown));
    assert!(started.elapsed() < check::DEADLINE);
    Ok(())
}

#[test]
fn a_target_is_the_pane_unless_disproved_outside_a_hook() {
    for (pane, target) in [
        (OwnPane::Confirmed(5), Some(5)),
        (doubted(Certainty::Unknown, false), Some(5)),
        (doubted(Certainty::Hidden, false), Some(5)),
        (doubted(Certainty::Disproved, true), Some(5)),
        (doubted(Certainty::Disproved, false), None),
        (OwnPane::None, None),
    ] {
        assert_eq!(pane.target(), target, "{pane:?}");
        assert_eq!(pane.id().is_some(), pane == OwnPane::Confirmed(5));
    }
}

#[test]
fn only_a_disproved_pane_gives_up_its_name_and_what_is_in_doubt_takes_nothing() {
    let caller = |pane: OwnPane| Caller::new(None, || pane);
    let refused = |caller: Caller| {
        let refused = caller.checked().err();
        refused.map(|refused| (refused.refusal.code, refused.exit))
    };
    let sure = caller(OwnPane::Confirmed(5));
    assert_eq!((sure.address.as_str(), sure.note()), ("@5", None));
    assert_eq!(refused(sure), None);

    for (certainty, takes) in [
        (Certainty::Unknown, Some((codes::CALLER_UNKNOWN, 4))),
        (Certainty::Hidden, None),
    ] {
        let doubted = caller(doubted(certainty, false));
        assert_eq!(doubted.address, "@5");
        let note = doubted.note().unwrap_or_default();
        assert!(note.contains("could not check"), "{note}");
        assert_eq!(refused(doubted), takes);
    }
    // A hook's pane is what it acts on, and not who it is either.
    for hook in [false, true] {
        let left = caller(doubted(Certainty::Disproved, hook));
        assert_ne!(left.address, "@5");
        assert_eq!(refused(left), Some((codes::USAGE_ERROR, 2)));
    }

    let named = Caller::new(Some("pi@7"), || unreachable!("an address was given"));
    assert_eq!((named.address.as_str(), &named.doubt), ("pi@7", &None));
    assert_eq!(refused(named), None);
}
