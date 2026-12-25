//! Cold-restart properties from historical launch and restore regressions.

use phux_core::{Actor, ExitOutcome, Op, TerminalLaunch};
use phux_protocol::ids::ResourceId as WireResourceId;
use phux_protocol::wire::frame::Outcome;

use super::*;
use crate::OrgStoreLocation;
use crate::runtime::{apps::terminal::test_support::terminal_state, startup::open_org_store};
use crate::state::{ActivationToken, TerminalTarget};

// Exhaust every ordering of three distinct panes. Together with the stop
// boundary or fresh launch position below, this gives reproducible schedules.
const PANE_ORDERS: [[usize; 3]; 6] = [
    [0, 1, 2],
    [0, 2, 1],
    [1, 0, 2],
    [1, 2, 0],
    [2, 0, 1],
    [2, 1, 0],
];

fn open(location: &OrgStoreLocation) -> SharedState {
    let state = terminal_state();
    open_org_store(&state, location).unwrap();
    state.with_mut(ServerState::persist_first_start).unwrap();
    state
}

fn retained_terminal(state: &mut ServerState, name: &str) -> ActivationToken {
    let (_, id) = state
        .create_terminal(
            TerminalTarget::NewSession {
                name,
                lifetime: phux_core::SessionLifetime::Persistent,
            },
            TerminalLaunch::default(),
            phux_core::ExitPolicy::Retain,
            &Actor::owner(),
        )
        .unwrap();
    state.activation_token(id).unwrap()
}

fn inventory(state: &SharedState, token: ActivationToken) -> ResourceRecord {
    page(
        state,
        OrgFilter::Resource(ow::resource_key(token.resource).unwrap()),
    )
    .resources
    .pop()
    .expect("pane survives the restart")
}

// 13196a6ee: a failure delivered after stop used to look like an ordinary
// failed launch. e811bc8c7: an undelivered report cannot prove launch failure.
#[test]
fn restart_properties_distinguish_interrupted_failed_and_unreported_launches() {
    for order in PANE_ORDERS {
        for stop_after in [None, Some(0), Some(1), Some(2)] {
            let case = format!("failure order {order:?}, stop boundary {stop_after:?}");
            let dir = tempfile::tempdir().unwrap();
            let location = OrgStoreLocation::Path(dir.path().join("org.sqlite3"));
            let state = open(&location);
            let tokens =
                state.with_mut(|s| ["one", "two", "three"].map(|name| retained_terminal(s, name)));
            let [first, second, unreported] = order.map(|index| tokens[index]);
            let failures = [first, second];
            let cutoff = stop_after.unwrap_or(failures.len());
            let (before_stop, after_stop) = failures.split_at(cutoff);
            for &token in before_stop {
                super::super::effects::fail_launch(&state, token);
            }
            if stop_after.is_some() {
                state.with_mut(ServerState::flush_reports_before_shutdown);
            }
            for &token in after_stop {
                super::super::effects::fail_launch(&state, token);
            }
            drop(state);

            let restarted = open(&location);
            let counts = restarted.with_mut(|s| s.reconcile_with(None, |_| panic!("no identity")));
            assert_eq!(counts.unresolved, 1, "{case}");
            assert_eq!((counts.lost, counts.unobserved), (0, 0), "{case}");

            let records = [first, second, unreported].map(|token| inventory(&restarted, token));
            for (index, record) in records.iter().enumerate() {
                let (expected_state, expected_outcome, restorable) = match index {
                    2 => (ExecState::Lost, None, false),
                    _ => (
                        ExecState::Failed,
                        Some(Outcome::Unobserved),
                        index >= cutoff,
                    ),
                };
                let activation = record.activation.unwrap();
                assert_eq!(activation.id.get(), 1, "{case}, pane {index}");
                assert_eq!(
                    (
                        activation.state,
                        activation.outcome,
                        activation.launch_interrupted
                    ),
                    (expected_state, expected_outcome, restorable),
                    "{case}, pane {index}"
                );
                assert_eq!(
                    record.ended_by_restart(),
                    restorable,
                    "{case}, pane {index}"
                );
                assert!(record.live.is_none(), "{case}, pane {index}");
            }

            drop(restarted);
            let again = open(&location);
            assert_eq!(
                again.with_mut(|s| s.reconcile_with(None, |_| panic!("no identity"))),
                crate::state::Reconciled::default(),
                "{case}"
            );
            assert_eq!(
                [first, second, unreported].map(|token| inventory(&again, token)),
                records,
                "{case}: reconciliation must persist without relaunching anything"
            );
        }
    }
}

fn save_pane(state: &mut ServerState, pane_id: u32) -> ActivationToken {
    let token = retained_terminal(state, &format!("saved-{pane_id}"));
    state
        .commit_system(Op::ResourceLaunchReported {
            resource: token.resource,
            activation: token.activation,
            launch: phux_core::LaunchSpec::Terminal(TerminalLaunch {
                pane_id: Some(pane_id),
                ..TerminalLaunch::default()
            }),
        })
        .unwrap();
    state.activation_ended(token, ExitOutcome::exited(0), false);
    token
}

// cd183e7b6: allocating IDs in relaunch order gave saved panes new
// identities, and a brand-new pane could take a saved pane's old ID.
#[test]
fn restart_properties_saved_ids_survive_every_relaunch_order() {
    let saved_ids = [1, 4, 7];
    for order in PANE_ORDERS {
        for fresh_after in 0..=saved_ids.len() {
            run(async {
                let case = format!("relaunch order {order:?}, fresh after {fresh_after}");
                let dir = tempfile::tempdir().unwrap();
                let location = OrgStoreLocation::Path(dir.path().join("org.sqlite3"));
                let state = open(&location);
                let saved = state.with_mut(|s| saved_ids.map(|id| save_pane(s, id)));
                drop(state);

                let restarted = open(&location);
                restarted.with_mut(ServerState::reserve_pane_ids);
                let root = CancellationToken::new();
                let (before_fresh, after_fresh) = order.split_at(fresh_after);
                let relaunch = |index: usize| {
                    let record = inventory(&restarted, saved[index]);
                    let result = handle(
                        &restarted,
                        CLIENT,
                        Command::ResourceRelaunch {
                            operation: op(u8::try_from(index + 2).unwrap()),
                            resource: record.key,
                            expected: record.revision,
                        },
                        &root,
                    );
                    assert!(
                        matches!(result, CommandResult::Accepted { .. }),
                        "{case}: {result:?}"
                    );
                    let live = inventory(&restarted, saved[index]).live;
                    assert_eq!(
                        live,
                        Some(WireResourceId::local(saved_ids[index])),
                        "{case}, pane {index}"
                    );
                };

                before_fresh.iter().copied().for_each(relaunch);
                let created = committed(handle(
                    &restarted,
                    CLIENT,
                    session_create(1, "fresh", true),
                    &root,
                ));
                let fresh_id = created.target.unwrap().resource.local_id().unwrap();
                assert!(
                    fresh_id > saved_ids[2],
                    "{case}: fresh pane got @{fresh_id}"
                );
                after_fresh.iter().copied().for_each(relaunch);
                root.cancel();
            });
        }
    }
}

/// Makes a pane that ends, and gives the numbers it and its session had.
fn passing_pane(state: &SharedState, name: &str) -> Option<(u32, u32)> {
    state.with_mut(|s| {
        let (_, id) = s
            .create_terminal(
                TerminalTarget::NewSession {
                    name,
                    lifetime: phux_core::SessionLifetime::Persistent,
                },
                TerminalLaunch::default(),
                phux_core::ExitPolicy::Remove,
                &Actor::owner(),
            )
            .ok()?;
        let session = s.registry().session_of(id)?;
        let numbers = (
            s.idspace.intern_resource(id).local_id()?,
            s.idspace.intern_session(session).get(),
        );
        s.retire_record(id, ExitOutcome::exited(0));
        Some(numbers)
    })
}

// `@5` in a script, a link, a grant or an inbox named the next new pane once
// its own had closed and the server had started again.
#[test]
fn a_number_is_never_given_twice_over_restarts_and_crashes()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("org.sqlite3");
    let location = OrgStoreLocation::Path(path.clone());
    let mut last = (0, 0);
    for run in 0..4 {
        // Dropped without a stop, like a crash.
        let state = open(&location);
        state.with_mut(ServerState::reserve_pane_ids);
        if run == 2 {
            // Its start failed before anybody was told its number.
            state.with_mut(|s| retained_terminal(s, "never shown"));
        }
        for pane in ["a", "b"] {
            let given = passing_pane(&state, &format!("{pane}{run}")).ok_or("no pane")?;
            assert!(given.0 > last.0, "run {run}: pane {given:?} after {last:?}");
            assert!(
                given.1 > last.1,
                "run {run}: session {given:?} after {last:?}"
            );
            last = given;
        }
    }

    // A phux that knows nothing of the record leaves the highest one stored.
    let state = open(&location);
    let kept = state.with_mut(|s| save_pane(s, last.0 + 40));
    drop(state);
    rusqlite::Connection::open(&path)?.execute("DELETE FROM meta WHERE k LIKE 'next_%'", [])?;
    let state = open(&location);
    state.with_mut(ServerState::reserve_pane_ids);
    let after = passing_pane(&state, "after").map(|given| given.0);
    assert_eq!(after, Some(last.0 + 41));
    assert!(state.with(|s| s.registry().resource_id(&kept.resource).is_some()));
    Ok(())
}
