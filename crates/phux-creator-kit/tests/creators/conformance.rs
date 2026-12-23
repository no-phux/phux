//! One set of checks, four creators that have nothing in common.

use phux_creator_kit::conformance::{Clock, check};
use phux_creator_kit::{BoardSubject, EchoSubject, StandInSubject, Subject, TimerSubject};

/// Every check that applies passes, and exactly these do not apply.
fn conforms<S: Subject>(make: impl Fn() -> S, skipped: &[&str]) {
    let verdict = check(Clock::Paused, make);
    assert_eq!(verdict.failures(), Vec::<String>::new(), "{verdict}");
    assert_eq!(verdict.skipped(), skipped, "{verdict}");
}

/// Together the four skip nothing: each check runs against at least one.
#[test]
fn creator_conformance() {
    conforms(
        EchoSubject::default,
        &[
            "starts_once_across_a_cut",
            "says_again_how_a_run_ended",
            "loses_no_record",
            "does_a_repeated_call_once",
            "refuses_a_stranger_core_let_through",
            "believes_no_name_without_evidence",
            "keeps_to_its_credit",
            "takes_one_answer_and_no_second",
            "asks_again_after_it_comes_back",
            "repeats_no_record_after_it_comes_back",
            "leaves_alone_what_was_closed_here",
            "takes_over_from_itself",
            "stays_away_once_it_was_replaced",
            "returns_from_a_cut_after_any_message",
            "leaves_no_name_when_it_goes_private",
        ],
    );
    conforms(
        BoardSubject::default,
        &[
            "starts_once_across_a_cut",
            "says_again_how_a_run_ended",
            "refuses_a_stranger_core_let_through",
            "believes_no_name_without_evidence",
            "takes_input_in_order",
            "serves_a_picture_of_its_stream",
            "keeps_to_its_credit",
            "takes_over_from_itself",
            "stays_away_once_it_was_replaced",
            "returns_from_a_cut_after_any_message",
            "leaves_no_name_when_it_goes_private",
        ],
    );
    conforms(
        StandInSubject::default,
        &[
            "starts_once_however_often_it_is_asked",
            "starts_once_across_a_cut",
            "says_why_it_can_not_start",
            "reviews_without_starting",
            "stops_when_asked_and_ends_once",
            "stops_at_once_when_told_to",
            "saves_what_a_later_run_can_start_from",
            "says_again_how_a_run_ended",
            "stops_what_was_stopped_while_it_was_away",
            "takes_input_in_order",
            "takes_a_size_and_goes_on",
            "serves_a_picture_of_its_stream",
        ],
    );
    conforms(
        TimerSubject::default,
        &[
            "refuses_a_stranger_core_let_through",
            "believes_no_name_without_evidence",
            "takes_input_in_order",
            "takes_a_size_and_goes_on",
            "serves_a_picture_of_its_stream",
            "takes_one_answer_and_no_second",
            "asks_again_after_it_comes_back",
            "leaves_alone_what_was_closed_here",
            "leaves_no_name_when_it_goes_private",
        ],
    );
}
