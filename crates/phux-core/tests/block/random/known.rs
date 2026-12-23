//! Histories that once broke a promise, or that random ones reach too seldom
//! to count on in a short run. The same judge watches them.

use phux_core::block::Side;

use super::heirs::Heir;
use super::later::{Later, Wait};
use super::play::play;
use super::step::PLAIN as NEW;
use super::step::{
    Act, Acts, Again, At, New, On, Pick, Start, Step, Tab, Target, Voice, Which, Who, Word,
};

const FIRST: Pick = Pick(0);
const SECOND: Pick = Pick(1);
/// One that is gone.
const GONE: Pick = Pick(240);

const fn on(host: u8, act: Act) -> Step {
    Step {
        host,
        who: Who::Owner,
        barred: None,
        act,
    }
}

const fn open(new: New, at: At) -> Act {
    Act::Open(new, at, On::Here, Voice::Creator)
}

const fn session(name: u8) -> Act {
    Act::Session {
        name,
        ephemeral: false,
        ensure: false,
        tabs: Vec::new(),
    }
}

/// 0: 5 s to undo it, 1: at once.
const fn close(target: Target, undo: u8) -> Act {
    Act::Close {
        target,
        undo,
        only_if_empty: false,
        force: false,
    }
}

/// Play one, and check that it got as far as it says: how many requests were
/// carried out and refused.
fn holds(history: Vec<Act>, reached: (u32, u32)) {
    let history: Vec<_> = history.into_iter().map(|act| on(0, act)).collect();
    holds_on(&history, reached);
}

fn holds_on(history: &[Step], reached: (u32, u32)) {
    let world = play(history, true);
    let tale = world.tale.unwrap_or_default().join("\n");
    assert!(world.faults.is_empty(), "{:#?}\n{tale}", world.faults);
    let requests = world
        .count
        .iter()
        .filter(|(name, _)| name.starts_with(char::is_uppercase));
    let sum = requests.fold((0, 0), |sum, (_, n)| (sum.0 + n.0, sum.1 + n.1));
    assert_eq!(sum, reached, "went another way\n{}", super::names(&tale));
}

#[test]
fn an_undo_does_not_join_a_closing_session() {
    let to_intake = At::Off(Some(SECOND), 0);
    let history = vec![
        session(1),
        open(NEW, At::Off(Some(FIRST), 0)),
        Act::Place(FIRST, to_intake),
        close(Target::Session(FIRST), 0),
        Act::Undo(SECOND),
    ];
    holds(history, (4, 1));
}

#[test]
fn a_run_that_was_replaced_keeps_what_a_newer_build_said() {
    let kept = New { keep: true, ..NEW };
    let history = vec![
        open(kept, At::NewTab(None, None)),
        Act::Report(FIRST, Word::Started, Which::Current, Voice::Creator),
        Act::Newer(1, FIRST),
        Act::Report(FIRST, Word::Ended(0), Which::Current, Voice::Creator),
        Act::RunAgain(FIRST, false),
    ];
    holds(history, (4, 0));
}

#[test]
fn a_tab_that_comes_back_has_what_a_newer_build_said() {
    let history = vec![
        open(NEW, At::NewTab(None, None)),
        Act::Newer(6, FIRST),
        Act::Newer(7, FIRST),
        Act::Place(FIRST, At::Off(None, 1)),
        Act::Undo(FIRST),
        Act::Restart(1, true),
    ];
    // The restart reports the run that was only starting as lost.
    holds(history, (4, 0));
}

#[test]
fn an_undo_that_no_longer_fits_is_refused_and_says_so() {
    // A block bound to the one that moved has come since.
    let bound = New {
        bound: Some(FIRST),
        ..NEW
    };
    let history = vec![
        session(1),
        open(NEW, At::NewTab(Some(FIRST), None)),
        Act::Place(FIRST, At::NewTab(Some(SECOND), None)),
        open(bound, At::Off(None, 0)),
        Act::Undo(SECOND),
    ];
    holds(history, (4, 1));
    // The session it came from has ended.
    let history = vec![
        session(1),
        open(NEW, At::Off(Some(FIRST), 0)),
        open(NEW, At::Off(Some(FIRST), 0)),
        Act::Lifetime(FIRST, true),
        Act::Place(FIRST, At::Off(Some(SECOND), 0)),
        close(Target::Block(SECOND), 1),
        Act::Undo(SECOND),
    ];
    holds(history, (6, 1));
    // Its name is taken.
    let history = vec![
        session(1),
        Act::SessionRename(FIRST, 2),
        session(1),
        Act::Undo(SECOND),
    ];
    holds(history, (3, 1));
}

#[test]
fn a_helper_that_reopens_its_lead_does_not_have_it_work_for_itself() {
    let lead = New { id: Some(0), ..NEW };
    let by_lead = Step {
        who: Who::Block(FIRST),
        ..on(0, open(NEW, At::Beside(FIRST, Side::Right, None)))
    };
    let by_helper = Step {
        who: Who::Block(FIRST),
        ..on(0, open(lead.clone(), At::NewTab(None, None)))
    };
    let shared = Act::ActsFor(FIRST, Acts::Shared, Voice::Creator);
    let history = [
        on(0, open(lead, At::NewTab(None, None))),
        on(0, shared),
        by_lead,
        on(0, close(Target::Block(FIRST), 1)),
        by_helper,
    ];
    holds_on(&history, (5, 0));
}

#[test]
fn an_answer_to_an_earlier_close_settles_no_later_one() {
    let borrow = |pick| {
        Act::Open(
            NEW,
            At::NewTab(None, None),
            On::Borrowed(0, pick),
            Voice::Server,
        )
    };
    let history = [
        on(1, open(NEW, At::NewTab(None, None))),
        on(0, borrow(FIRST)),
        on(0, close(Target::Block(FIRST), 1)),
        // There, and back with the answer.
        on(0, Act::Mail(FIRST)),
        on(0, Act::Mail(FIRST)),
        // From a list that is older than the close.
        on(0, borrow(GONE)),
        on(0, close(Target::Block(FIRST), 1)),
        on(0, Act::Retry(Pick(2), Again::Same)),
    ];
    holds_on(&history, (7, 1));
}

#[test]
fn what_is_bound_to_a_block_on_another_host_ends_there_with_it() {
    let bound = New {
        bound: Some(FIRST),
        ..NEW
    };
    let there = |new, at| Act::Open(new, at, On::There(0), Voice::Server);
    let history = vec![
        there(NEW, At::NewTab(None, None)),
        there(bound, At::Off(None, 0)),
        Act::Report(FIRST, Word::Ended(0), Which::Current, Voice::Server),
    ];
    holds(history, (3, 0));
}

#[test]
fn a_block_is_not_drawn_in_what_is_drawn_in_it() {
    let inside = |pick| New {
        runs_in: Some(pick),
        ..NEW
    };
    let history = vec![
        open(NEW, At::NewTab(None, None)),
        open(inside(FIRST), At::With(None)),
        open(inside(SECOND), At::With(None)),
        Act::Rebind(SECOND, None, Some(Pick(2)), Voice::Creator),
    ];
    holds(history, (4, 0));
}

#[test]
fn one_block_out_of_reach_keeps_the_whole_tab_open() {
    let two = Tab {
        stacks: vec![vec![NEW, NEW]],
        front: 0,
        locked: false,
        name: None,
    };
    for undo in [0, 1] {
        let barred = Step {
            barred: Some((0, Target::Block(SECOND))),
            ..on(0, close(Target::Tab(FIRST), undo))
        };
        let history = [on(0, Act::TabOpen(FIRST, None, two.clone())), barred];
        holds_on(&history, (1, 1));
    }
}

#[test]
fn a_run_stays_with_the_registration_that_has_it() {
    let talk = New {
        start: Start::Already,
        id: Some(0),
        ..NEW
    };
    let says = |word, voice| Act::Report(FIRST, word, Which::Current, voice);
    let history = vec![
        open(talk.clone(), At::Off(None, 0)),
        // Another window of the same program opens; the first one stays.
        Act::CreatorBack(0, true),
        says(Word::Resumed, Voice::Creator),
        open(talk, At::Off(None, 0)),
        Act::Withdraw(FIRST, 3, Voice::Creator),
        // The first one lost it, so now the other may have it.
        says(Word::Lost, Voice::Sibling),
        says(Word::Resumed, Voice::Creator),
        // And back, once the one that has it is gone.
        Act::RegistrationGone(0, true),
        says(Word::Lost, Voice::Server),
        Act::CreatorBack(0, true),
        says(Word::Resumed, Voice::Creator),
    ];
    // Carried out: open, lost, resumed, lost, resumed.
    holds(history, (5, 3));
}

#[test]
fn a_row_of_bound_blocks_ends_at_64() {
    let below = |pick| New {
        bound: Some(pick),
        ..NEW
    };
    let last = Pick(63);
    // 62 under one that is here: one more fits, and then no other.
    let history = vec![
        open(NEW, At::NewTab(None, None)),
        Act::Chain(FIRST, 62),
        open(below(Pick(62)), At::Off(None, 0)),
        open(below(last), At::Off(None, 0)),
        // The whole row under another block would be too long as well.
        open(NEW, At::NewTab(None, None)),
        Act::Rebind(FIRST, Some(Pick(64)), None, Voice::Server),
        // It closes as one.
        close(Target::Block(FIRST), 1),
    ];
    holds(history, (4, 2));
}

#[test]
fn the_entries_of_an_old_layout_come_move_and_go() {
    let arrange = |without, entry| Act::Arrange {
        session: FIRST,
        turn: 0,
        without,
        apart: None,
        stale: false,
        entry,
    };
    let history = vec![
        open(NEW, At::NewTab(None, None)),
        // In a tab of its own, pointed elsewhere, left out, and back in.
        arrange(None, Some(0)),
        arrange(None, Some(0)),
        arrange(Some(SECOND), None),
        arrange(None, Some(3)),
        Act::Restart(1, true),
    ];
    // The restart reports the run that was only starting as lost.
    holds(history, (6, 0));
}

#[test]
fn an_old_layout_does_not_undo_what_its_client_did_not_see() {
    let stale = Act::Arrange {
        session: FIRST,
        turn: 0,
        without: None,
        apart: None,
        stale: true,
        entry: None,
    };
    let history = vec![
        open(NEW, At::NewTab(None, None)),
        Act::TabRename(FIRST, Some(1)),
        stale,
    ];
    holds(history, (2, 1));
}

/// The request that opened a helper said whom it works for, by name.
#[test]
fn a_block_not_shared_any_more_is_named_in_no_answer() {
    let helper = New {
        acts: Acts::For(FIRST),
        ..NEW
    };
    let by_lead = Step {
        who: Who::Block(FIRST),
        ..on(0, open(helper, At::NewTab(None, None)))
    };
    let history = [
        on(0, open(NEW, At::NewTab(None, None))),
        by_lead,
        on(0, Act::Withdraw(FIRST, 3, Voice::Creator)),
    ];
    holds_on(&history, (3, 0));
}

/// A run goes to a registration with a proof: it must be told of a stop, a
/// new server must still look at the run, and the one before must not take it
/// back once the new one is away, nor settle what waits to stop.
#[test]
fn a_proven_registration_gets_a_run_with_all_that_is_open_about_it() {
    let plain = Heir {
        run: FIRST,
        stopped: false,
        restarted: false,
        gone: false,
        wrong: None,
        says: Ok(Word::Ended(0)),
    };
    let going = || {
        vec![
            open(NEW, At::NewTab(None, None)),
            Act::Report(FIRST, Word::Started, Which::Current, Voice::Creator),
        ]
    };
    let after = |more: Vec<Act>| [going(), more].concat();
    let stopped = Heir {
        stopped: true,
        ..plain
    };
    holds(after(vec![Act::Heir(stopped)]), (4, 1));
    let taken_back = Heir {
        gone: true,
        says: Err(2),
        ..plain
    };
    holds(after(vec![Act::Heir(taken_back)]), (3, 1));
    let closed = close(Target::Block(FIRST), 1);
    holds(after(vec![closed, Act::Heir(taken_back)]), (4, 1));
    let restarted = Heir {
        restarted: true,
        ..plain
    };
    let history = after(vec![Act::Heir(restarted)]);
    let history: Vec<_> = history.into_iter().map(|act| on(0, act)).collect();
    let world = play(&history, true);
    assert!(world.faults.is_empty(), "{:#?}", world.faults);
}

/// Play one that takes back an announced block after 90 days or at once.
fn later(chosen: Option<bool>, wait: Wait, again: Result<(), bool>) {
    let mail = New {
        start: Start::Already,
        id: Some(0),
        ..NEW
    };
    let block = FIRST;
    let history = [
        on(0, open(mail, At::NewTab(None, None))),
        on(
            0,
            Act::Later(Later {
                block,
                chosen,
                wait,
                again,
            }),
        ),
    ];
    let world = play(&history, true);
    assert!(world.faults.is_empty(), "{:#?}", world.faults);
    assert_eq!(world.count["Withdraw"], (1, 0));
    assert_eq!(world.count["Open"], (2, 0));
}

/// Its creator can't show to all what a person kept to themselves, however
/// long ago, nor hide what they shared.
#[test]
fn what_a_person_lets_see_something_outlives_it() {
    for wait in [Wait::No, Wait::Long(99)] {
        for announced in [false, true] {
            later(Some(true), wait, Err(announced));
            later(Some(false), wait, Err(announced));
            later(None, wait, Err(announced));
        }
    }
}

/// Another host sends what it asked for months ago once more. The run it
/// starts must not be taken for the first one.
#[test]
fn an_old_request_from_another_host_does_not_begin_a_run_again() {
    let talk = New { id: Some(1), ..NEW };
    let there = Act::Open(talk, At::NewTab(None, None), On::There(1), Voice::Server);
    let again = Later {
        block: FIRST,
        chosen: None,
        wait: Wait::Long(99),
        again: Ok(()),
    };
    let history = [
        on(0, there),
        on(0, Act::Mail(FIRST)),
        on(2, Act::Later(again)),
    ];
    let world = play(&history, true);
    assert!(world.faults.is_empty(), "{:#?}", world.faults);
    assert_eq!(world.count["Open"], (3, 0));
}

/// The server was asked to stop a program of its own and went before it was
/// done. The next one finds the program still there.
#[test]
fn a_new_server_stops_what_the_last_one_was_asked_to() {
    let heir = Heir {
        run: FIRST,
        stopped: true,
        restarted: true,
        gone: false,
        wrong: None,
        says: Ok(Word::Saved(false)),
    };
    // Every other report has a process.
    for before in 0..2 {
        let mut history = vec![on(0, open(NEW, At::NewTab(None, None)))];
        history.extend((0..before).map(|_| on(0, session(1))));
        let started = Act::Report(FIRST, Word::Started, Which::Current, Voice::Creator);
        history.extend([on(0, started), on(0, Act::Heir(heir))]);
        let world = play(&history, true);
        assert!(world.faults.is_empty(), "{:#?}", world.faults);
        assert_eq!(world.count["StopRun"], (1, 0));
    }
}

/// Its block is gone and it must still stop. Someone lost it and says so with
/// a number nobody has: the stop stays with who had it.
#[test]
fn a_pending_stop_does_not_go_to_a_registration_of_long_ago() {
    let history = vec![
        open(NEW, At::NewTab(None, None)),
        close(Target::Block(FIRST), 1),
        Act::CreatorGone(0, false),
        Act::Report(GONE, Word::Resumed, Which::Current, Voice::Server),
        Act::Report(GONE, Word::Started, Which::Current, Voice::Server),
    ];
    holds(history, (2, 2));
}

/// Lost after someone wanted it stopped, a run that is back still stops.
#[test]
fn a_run_that_was_lost_and_is_back_stops_after_all() {
    let kept = |word| Act::Report(FIRST, word, Which::Current, Voice::Creator);
    let heir = Heir {
        run: FIRST,
        stopped: true,
        restarted: true,
        gone: false,
        wrong: None,
        says: Ok(Word::Saved(false)),
    };
    let history = [
        // So that the next report names a process, and it may be there still.
        session(1),
        open(NEW, At::NewTab(None, None)),
        kept(Word::Started),
        Act::Heir(heir),
        kept(Word::Lost),
        kept(Word::Resumed),
    ];
    let history = history.map(|act| on(0, act));
    let world = play(&history, true);
    assert!(world.faults.is_empty(), "{:#?}", world.faults);
    assert_eq!(world.count["RunResumed"], (1, 0));
}

/// Its creator lost a run it was to stop, and is the one to say so when it has
/// it again: the server asks nobody meanwhile, as it does for its own.
#[test]
fn a_stop_of_what_a_creator_runs_waits_for_the_creator() {
    let outside = || New { facts: 1, ..NEW };
    let says = |word| Act::Report(FIRST, word, Which::Current, Voice::Creator);
    let heir = Heir {
        run: FIRST,
        stopped: true,
        restarted: false,
        gone: false,
        wrong: None,
        says: Ok(Word::Saved(false)),
    };
    for before in 0..2 {
        // Every other report names a process.
        let mut history = vec![open(outside(), At::NewTab(None, None))];
        history.extend((0..before).map(|_| session(1)));
        history.extend([says(Word::Started), Act::Heir(heir)]);
        history.extend([says(Word::Lost), says(Word::Resumed)]);
        let history: Vec<_> = history.into_iter().map(|act| on(0, act)).collect();
        let world = play(&history, true);
        assert!(world.faults.is_empty(), "{:#?}", world.faults);
        assert_eq!(world.count["RunLost"], (1, 0));
        assert_eq!(world.count["RunResumed"], (1, 0));
    }
}

/// Closed and opened again while the registration that must stop its first run
/// is still here: the next one can't take the block back, and is told why.
#[test]
fn a_withdrawal_waits_for_who_still_stops_an_earlier_run() {
    let talk = || New { id: Some(1), ..NEW };
    let history = vec![
        open(talk(), At::NewTab(None, None)),
        close(Target::Block(FIRST), 1),
        Act::CreatorBack(0, true),
        open(talk(), At::NewTab(None, None)),
        Act::Withdraw(FIRST, 0, Voice::Creator),
    ];
    holds(history, (3, 1));
}
