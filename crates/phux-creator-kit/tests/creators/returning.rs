//! Creators with one fault each in how they leave and come back.

use phux_creator_kit::{StandInSubject, TimerSubject};
use serde_json::{Value, json};

use super::planted::{ToCore, ToCreator, caught, drop_all, is, same, when};

/// Faults in how it leaves and comes back.
#[test]
fn every_fault_in_coming_back_is_caught() {
    let silent: ToCreator = |line| drop_all(line, "block_closed");
    caught(
        TimerSubject::default,
        "answers_for_what_was_closed_while_it_was_away",
        "goes on with a job that was closed",
        |line, _| same(line),
        silent,
    );
    caught(
        TimerSubject::default,
        "answers_for_what_was_closed_while_it_was_away",
        "lets go of a job it was asked to run",
        |line, _| {
            when(line, "block_ended", |line| {
                line["type"] = json!("block_lost");
            })
        },
        same,
    );
    caught(
        TimerSubject::default,
        "starts_once_across_a_cut",
        "does not say what it still runs",
        |line, _| drop_all(line, "run_resumed"),
        same,
    );
    let anonymous: ToCore =
        |line, _| when(line, "creator_register", |line| line["proof"] = Value::Null);
    caught(
        StandInSubject::default,
        "takes_over_from_itself",
        "does not prove who it is",
        anonymous,
        same,
    );
    caught(
        TimerSubject::default,
        "returns_from_a_cut_after_any_message",
        "leaves out what it has when it comes back",
        |line, _| {
            let back = line["generation"].as_u64() > Some(3);
            if back {
                drop_all(line, "run_resumed")
            } else {
                same(line)
            }
        },
        same,
    );
    caught(
        TimerSubject::default,
        "stays_away_once_it_was_replaced",
        "connects again whatever it is told",
        |line, _| same(line),
        |line| drop_all(line, "creator_replaced"),
    );
    // It says everything again, whatever core has, and as if it were new.
    caught(
        StandInSubject::default,
        "repeats_no_record_after_it_comes_back",
        "numbers what it repeats anew",
        |line, _| {
            when(line, "block_output", |line| {
                let generation = line["generation"].as_u64().unwrap();
                let seq = &mut line["item"]["record"]["source_seq"];
                if let Some(old) = seq.as_u64() {
                    *seq = json!((generation - 1) * 4 + old);
                }
            })
        },
        |line| {
            when(line, "block_announced", |line| {
                if line["answer"]["ok"]["known"].is_object() {
                    line["answer"]["ok"]["known"]["logs"] = json!({});
                }
            })
        },
    );
    caught(
        TimerSubject::default,
        "says_again_how_a_run_ended",
        "believes that whatever it said arrived",
        |line, _| {
            let again = is(&line, "block_ended") && line["generation"].as_u64() > Some(1);
            if again { vec![] } else { vec![line] }
        },
        same,
    );
    caught(
        StandInSubject::default,
        "leaves_no_name_when_it_goes_private",
        "only leaves it out of its list",
        |line, _| drop_all(line, "block_withdraw_external"),
        same,
    );
}
