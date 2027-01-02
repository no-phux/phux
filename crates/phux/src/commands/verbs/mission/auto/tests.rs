//! One test for each thing that can become of a task.

use super::*;

const MINUTE: u64 = 60_000;

fn task(number: u32, state: State) -> Seen {
    let is_begun = !matches!(state, State::Open | State::Taken);
    Seen {
        number,
        state,
        at: is_begun.then(|| format!("@{number}")),
        is_begun,
        said: None,
        print: format!("words of {number}"),
    }
}

fn look(tasks: &[State]) -> Look {
    let tasks = (1..).zip(tasks);
    Look {
        session: wire::SessionKey::from_bytes([1; 16]),
        tasks: tasks.map(|(number, state)| task(number, *state)).collect(),
    }
}

/// Two at once, and task 1 of four is started at 0.
fn begun() -> Auto {
    begun_with(2)
}

fn begun_with(most: u32) -> Auto {
    let look = look(&[State::Open; 4]);
    let mut auto = Auto::new(&look, most);
    assert_eq!(auto.next(&look, 0), Some(1));
    auto
}

/// Three that wait, after the first.
fn with(first: State) -> Look {
    look(&[first, State::Open, State::Open, State::Open])
}

#[test]
fn the_next_one_waits_for_a_sign_of_work() {
    let mut auto = begun();
    assert_eq!(auto.next(&with(State::Working), MINUTE), None);
    assert_eq!(auto.next(&with(State::Working), 2 * MINUTE), Some(2));

    let mut auto = begun();
    let mut said = with(State::Working);
    said.tasks[0].said = Some(5);
    assert_eq!(auto.next(&said, 10), Some(2));

    let mut auto = begun();
    assert_eq!(auto.next(&with(State::Done), 10), Some(2));
}

#[test]
fn never_more_at_once_than_was_allowed() {
    // Whoever started them, and whatever they wait for.
    for state in [
        State::Running,
        State::AsksYou,
        State::Idle,
        State::Starting,
        State::Away,
    ] {
        let look = look(&[state, State::Working, State::Open]);
        assert_eq!(Auto::new(&look, 2).next(&look, 0), None, "{state:?}");
        assert_eq!(Auto::new(&look, 3).next(&look, 0), Some(3), "{state:?}");
    }
    // A person who does one needs no agent.
    let look = look(&[State::Taken, State::Working, State::Open]);
    assert_eq!(Auto::new(&look, 2).next(&look, 0), Some(3));
}

#[test]
fn the_first_that_ends_without_work_stops_it() {
    for (state, at, why) in [
        (State::Stopped, 1, "task 1 ended and is not done (@1)"),
        (State::Starting, 2 * MINUTE, "task 1 did not start (@1)"),
        (State::Open, 2 * MINUTE, "task 1 did not start"),
    ] {
        let mut auto = begun();
        assert_eq!(auto.next(&with(state), at), None);
        assert_eq!(auto.stopped.as_deref(), Some(why));
        assert_eq!(auto.next(&with(State::Done), at), None, "it stays so");
    }
    let mut gone = with(State::Open);
    gone.tasks[0].is_begun = true;
    let mut auto = begun();
    assert_eq!(auto.next(&gone, 1), None);
    let why = "task 1 ended and is not done";
    assert_eq!(auto.stopped.as_deref(), Some(why));
}

/// A person did that, so it is no failure, whether it is undone or not.
#[test]
fn a_killed_one_leaves_its_place_to_the_next() {
    let mut killed = begun_with(1);
    assert_eq!(killed.next(&with(State::Closing), 1), Some(2));
    let second = |first: State| look(&[first, State::Working, State::Open, State::Open]);

    let mut undone = killed.clone();
    assert_eq!(undone.next(&second(State::Working), 2), None);
    undone.next(&second(State::Stopped), 3);
    let why = "task 1 ended and is not done (@1)";
    assert_eq!(undone.stopped.as_deref(), Some(why), "it is looked after");

    let mut gone = second(State::Open);
    gone.tasks[0].is_begun = true;
    let mut again = second(State::Starting);
    again.tasks[0].at = Some("@9".to_owned());
    for later in [gone, again] {
        let mut auto = killed.clone();
        auto.next(&later, 5 * MINUTE);
        assert_eq!(auto.stopped, None);
    }
}

/// Quiet is what its agent says, however long it takes.
#[test]
fn an_agent_that_works_is_never_quiet() {
    for state in [State::Working, State::Running, State::AsksYou] {
        let mut auto = begun_with(1);
        for at in 1..600 {
            auto.next(&with(state), at * MINUTE);
        }
        assert_eq!(auto.stopped, None, "{state:?}");
    }
    for state in [State::Idle, State::SaysDone] {
        let mut auto = begun_with(1);
        auto.next(&with(State::Working), 10 * MINUTE);
        auto.next(&with(state), 11 * MINUTE);
        auto.next(&with(State::Working), 12 * MINUTE);
        auto.next(&with(state), 20 * MINUTE);
        auto.next(&with(state), 22 * MINUTE - 1);
        assert_eq!(auto.stopped, None, "{state:?}");
        auto.next(&with(state), 22 * MINUTE);
        let why = "task 1 went quiet and is not done (@1)";
        assert_eq!(auto.stopped.as_deref(), Some(why));
    }
}

/// Who may write to the session can add a task, change one, or open one again.
#[test]
fn only_what_the_owner_saw_is_started() {
    let seen = look(&[State::Open, State::Open]);
    let mut auto = Auto::new(&seen, 8);
    let mut other = look(&[State::Open, State::Open, State::Open]);
    other.tasks[0].print = "other words".to_owned();
    assert_ne!(seen.print(), other.print());
    assert_eq!(auto.next(&other, 0), Some(2));
    other.tasks[1] = task(2, State::Done);
    assert_eq!(auto.next(&other, 1), None);
    // What was begun or finished is not new, even if its record says so.
    other.tasks[1] = task(2, State::Open);
    assert_eq!(auto.next(&other, 2), None);
    auto.add(3, "words of 4".to_owned());
    assert_eq!(auto.next(&other, 3), None);
    auto.add(3, "words of 3".to_owned());
    assert_eq!(auto.next(&other, 4), Some(3));
    assert_eq!(auto.stopped, None);
}

#[test]
fn an_upgrade_keeps_all_of_it() -> serde_json::Result<()> {
    let auto = begun();
    let mut again: Auto = serde_json::from_str(&serde_json::to_string(&auto)?)?;
    assert_eq!(again, auto);
    assert_eq!(again.next(&with(State::Done), 1), Some(2));
    Ok(())
}

/// Nobody is there to notice it, so its agent reads nothing.
#[test]
fn a_task_that_is_changed_once_it_started_stops_it() {
    let mut auto = begun();
    let mut changed = with(State::Working);
    changed.tasks[0].print = "other words".to_owned();
    assert_eq!(auto.next(&changed, 1), None);
    let why = "task 1 was changed since you saw it (@1)";
    assert_eq!(auto.stopped.as_deref(), Some(why));
    // Go on says yes to it as it is now.
    let mut again = Auto::new(&changed, 1).after(auto, &changed, 2);
    assert_eq!(again.next(&changed, 3), None);
    assert_eq!(again.stopped, None);
    changed.tasks[0].state = State::Stopped;
    again.next(&changed, 4);
    assert!(again.stopped.is_some());
}

/// Another number, Go on, or the switch on another board.
#[test]
fn turned_on_again_it_still_looks_after_what_it_started() {
    let mut before = begun();
    before.next(&with(State::Working), 1);
    let look = with(State::Working);
    let mut again = Auto::new(&look, 3).after(before.clone(), &look, 2);
    assert_eq!(again.next(&look, 3), None, "the first has still to show it");
    assert_eq!(again.next(&with(State::Stopped), 4), None);
    assert!(again.stopped.is_some());

    // What it stopped for is not looked at twice.
    let ended = with(State::Stopped);
    let mut again = Auto::new(&ended, 3).after(again, &ended, 5);
    assert_eq!(again.next(&ended, 6), Some(2));
    assert_eq!(again.stopped, None);
    // The one that is about to start is no news.
    assert!(!again.is_new(&ended.tasks[1]) && !again.is_new(&ended.tasks[2]));
}

/// Somebody was faster: that is no failure.
#[test]
fn a_task_that_another_started_is_left_to_them() {
    let mut auto = begun();
    auto.forget(1);
    assert_eq!(auto.next(&with(State::Working), 1), Some(2));
    assert_eq!(auto.next(&with(State::Stopped), 2), None);
    assert_eq!(auto.stopped, None);
}

#[test]
fn what_was_quiet_once_and_works_again_is_still_looked_after() {
    let mut auto = begun();
    let of = |one, two| look(&[one, two, State::Open]);
    assert_eq!(
        auto.next(&of(State::Working, State::Open), 2 * MINUTE),
        Some(2)
    );
    // 2 ends while 1 happens to be idle for a moment.
    assert_eq!(
        auto.next(&of(State::Idle, State::Stopped), 3 * MINUTE),
        None
    );
    assert!(auto.stopped.is_some());
    // Ten minutes later 1 works, and the owner presses Go on.
    let now = of(State::Working, State::Stopped);
    let mut again = Auto::new(&now, 1).after(auto, &now, 13 * MINUTE);
    assert_eq!(again.next(&now, 13 * MINUTE), None);
    // Then 1 ends without its work.
    again.next(&of(State::Stopped, State::Stopped), 14 * MINUTE);
    assert!(again.stopped.is_some(), "it starts the next into the same");
}

#[test]
fn go_on_after_one_went_quiet_goes_on() {
    let mut auto = begun_with(1);
    auto.next(&with(State::Idle), MINUTE);
    auto.next(&with(State::Idle), 4 * MINUTE);
    assert!(auto.stopped.is_some());
    let now = with(State::Idle);
    let mut again = Auto::new(&now, 1).after(auto, &now, 5 * MINUTE);
    assert_eq!(again.next(&now, 5 * MINUTE), Some(2));
    // If it works again it is one like the others.
    let both = look(&[State::Working, State::Done, State::Open]);
    assert_eq!(again.next(&both, 6 * MINUTE), None);
    let ended = look(&[State::Stopped, State::Done, State::Open]);
    assert_eq!(again.next(&ended, 7 * MINUTE), None);
    assert!(again.stopped.is_some());
}
