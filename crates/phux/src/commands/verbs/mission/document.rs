//! The board as Markdown, for every client that shows a document. What its
//! links do is in `docs/creator-documents.md`.
//!
//! Titles and lines are other people's words. All of them go through [`words`],
//! so none can become a button or a heading.

use std::fmt::Write as _;

use phux_core::PrincipalId;
use phux_core::block::Open;
use phux_resource::creator;
use unicode_width::UnicodeWidthStr as _;

use super::auto::{Auto, Look, Seen};
use super::board::{Board, State, span};
use super::creator::{AUTO, AUTO_OFF, DONE, REOPEN, START, TAKE};
use super::record::Task;
use crate::commands::pair::percent_encode;

/// Of what is done, this many of the newest have a row. All are counted.
const DONE_ROWS: usize = 20;
/// Characters of a cell. `phux mission show N` has all of it.
const LONGEST: usize = 160;

const HEAD: [&str; COLUMNS] = ["", "task", "state", "who", "since", "", ""];
const COLUMNS: usize = 7;

type Row = [String; COLUMNS];

/// What somebody else wrote, as words and nothing else.
fn words(text: &str) -> String {
    let mut chars = text.chars();
    let mut cut: String = chars.by_ref().take(LONGEST).collect();
    if chars.next().is_some() {
        cut.push('…');
    }
    creator::words(&cut)
}

/// A person: who reads it sees "you" for themselves.
fn person(name: &str, principal: &Open<PrincipalId>) -> String {
    let is = match principal.known() {
        Some(PrincipalId::Owner) => "owner".to_owned(),
        Some(PrincipalId::Credential(id)) => format!("credential/{}", percent_encode(id)),
        _ => return words(name),
    };
    format!("[{}](phux:who/{is})", words(name))
}

/// A word in the colour of what it means.
fn state(state: State) -> String {
    let word = state.word().replace('_', " ");
    let means = match state {
        State::Open | State::Idle | State::Dropped => "quiet",
        State::Taken | State::Starting | State::Running | State::Working => "busy",
        State::AsksYou | State::SaysDone => "warn",
        State::Stopped | State::Away => "bad",
        State::Done => "good",
    };
    format!("[{word}](phux:as/{means})")
}

fn button(label: &str, method: &str, task: u32) -> String {
    format!("[{label}](phux:do/{method}?task={task})")
}

/// What a person can do about a task that stands there.
fn buttons(state: State, task: u32, agents: bool) -> String {
    let start = agents.then(|| button("Start", START, task));
    let take = || button("Take", TAKE, task);
    match state {
        State::Open => start
            .into_iter()
            .chain([take()])
            .collect::<Vec<_>>()
            .join(" "),
        State::Stopped => start.unwrap_or_else(take),
        State::Taken | State::Running | State::Idle | State::SaysDone => button("Done", DONE, task),
        State::Done | State::Dropped => button("Reopen", REOPEN, task),
        State::Starting | State::Working | State::AsksYou | State::Away => String::new(),
    }
}

/// `now`, `12m`: nothing that is another one every second.
fn since(task: &Task, now: u64) -> String {
    let ago = Board::last(task).map(|at| now.saturating_sub(at));
    ago.map_or_default(|ago| {
        if ago < 60_000 {
            "now".to_owned()
        } else {
            span(ago)
        }
    })
}

fn block(at: &str) -> String {
    format!("[{at}](phux://pane/{at})")
}

/// Who said that it is done.
fn finisher(task: &Task) -> Option<String> {
    let done = task.done.as_ref()?;
    let by = done.by.as_deref()?;
    let is_block = by
        .strip_prefix('@')
        .is_some_and(|number| number.parse::<u32>().is_ok());
    Some(match &done.principal {
        Some(principal) => person(by, principal),
        None if is_block => block(by),
        None => words(by),
    })
}

/// Who does it, else who finished it.
fn who(board: &Board, task: &Task) -> String {
    let taken = || {
        let by = &task.taken.as_ref()?.by;
        Some(person(&by.name, &by.principal))
    };
    let at = board.at(task).as_deref().map(block);
    let who = at.or_else(taken).or_else(|| finisher(task));
    who.unwrap_or_default()
}

/// What comes next, or what proves it. Who said that it is done is named only
/// when that is not who did it: a narrow tile has no room to say it twice.
fn line(board: &Board, task: &Task) -> String {
    let Some(done) = &task.done else {
        return words(&board.line(task));
    };
    let text = words(&done.said_by(None));
    match finisher(task).filter(|by| *by != who(board, task)) {
        Some(by) if done.proof.is_some() => format!("{text}, by {by}"),
        Some(by) => format!("{text}, says {by}"),
        None => text,
    }
}

fn row(board: &Board, number: u32, task: &Task, agents: bool, now: u64) -> Row {
    let is = board.state(task);
    [
        number.to_string(),
        words(&task.title),
        state(is),
        who(board, task),
        since(task, now),
        line(board, task),
        buttons(is, number, agents),
    ]
}

/// The table, with its columns padded so that it reads as text too. A column
/// that says nothing of any task is left out.
fn table(rows: &[Row]) -> String {
    let said = (0..COLUMNS).filter(|&at| rows.iter().any(|row| !row[at].is_empty()));
    let columns: Vec<_> = said
        .map(|at| {
            let cells = rows.iter().map(|row| row[at].width());
            (at, cells.fold(HEAD[at].width().max(3), usize::max))
        })
        .collect();
    let mut table = String::new();
    let mut line = |cell: &dyn Fn(usize, usize) -> String| {
        for &(at, width) in &columns {
            let cell = cell(at, width);
            let pad = width - cell.width();
            let _ = write!(table, "| {cell}{:pad$} ", "");
        }
        table.push_str("|\n");
    };
    line(&|at, _| HEAD[at].to_owned());
    line(&|_, width| "-".repeat(width));
    for row in rows {
        line(&|at, _| row[at].clone());
    }
    table
}

/// `**3** of 7 done, 1 asks you, 2 working`.
fn counts(board: &Board) -> String {
    let all = board.mission().tasks.len() - board.count(State::Dropped);
    let mut counts = format!("**{}** of {all} done", board.count(State::Done));
    for (state, word) in [
        (State::AsksYou, "asks you"),
        (State::SaysDone, "to be checked"),
        (State::Stopped, "stopped"),
        (State::Working, "working"),
    ] {
        let count = board.count(state);
        if count > 0 {
            let _ = write!(counts, ", {count} {word}");
        }
    }
    counts
}

fn numbers(tasks: &[u32]) -> String {
    let each: Vec<_> = tasks.iter().map(u32::to_string).collect();
    each.join(", ")
}

/// The line of the switch that starts the next task by itself: off, on, or
/// stopped and why. Nothing when there is nothing to start.
pub(super) fn switch(auto: Option<&Auto>, look: &Look, agents: bool) -> String {
    let on = |label: &str, most: u32| {
        format!(
            "[{label}](phux:do/{AUTO}?most={most}&print={})",
            look.print()
        )
    };
    let Some(auto) = auto else {
        let is_of_use = agents && look.open().next().is_some();
        return if is_of_use {
            on("Start the next by itself", 1)
        } else {
            String::new()
        };
    };
    if let Some(why) = &auto.stopped {
        let mut line = format!("[Stopped](phux:as/bad): {}.", words(why));
        let others = auto.going_on(look);
        let _ = match others.as_slice() {
            [] => Ok(()),
            [one] => write!(line, " Task {one} still runs."),
            _ => write!(line, " Tasks {} still run.", numbers(&others)),
        };
        let _ = write!(
            line,
            " {} [Turn off](phux:do/{AUTO_OFF})",
            on("Go on", auto.most)
        );
        return line;
    }
    let seen: Vec<_> = look.open().filter(|task| auto.may_start(task)).collect();
    let new: Vec<_> = look.open().filter(|task| auto.is_new(task)).collect();
    let of = |tasks: Vec<&Seen>| numbers(&tasks.iter().map(|task| task.number).collect::<Vec<_>>());
    let next = if seen.is_empty() {
        "no task waits".to_owned()
    } else {
        format!("next {}", of(seen))
    };
    let mut line = format!(
        "[Starts by itself](phux:as/busy), {} at once: {next}. [Stop](phux:do/{AUTO_OFF})",
        auto.most
    );
    if !new.is_empty() {
        let _ = write!(
            line,
            "\n\nNew or changed, and not in it: {}. {}",
            of(new),
            on("Take them in", auto.most)
        );
    }
    line
}

/// The whole board. With `agents` it has buttons that start one, and `switch`
/// is the line of [`switch`].
pub(super) fn page(board: &Board, agents: bool, switch: &str, now: u64) -> String {
    let mission = board.mission();
    let mut page = format!("# {}\n\n", words(&mission.goal));
    if mission.tasks.is_empty() {
        page.push_str("No task yet. `phux mission add TITLE` adds one.\n");
        if !switch.is_empty() {
            let _ = writeln!(page, "\n{switch}");
        }
        return page;
    }
    let _ = writeln!(page, "{}\n", counts(board));
    if !switch.is_empty() {
        let _ = writeln!(page, "{switch}\n");
    }
    let of = |state: State| {
        let tasks = mission.tasks.iter();
        tasks.filter(move |(_, task)| board.state(task) == state)
    };
    let mut done: Vec<_> = of(State::Done).collect();
    done.sort_by_key(|(_, task)| std::cmp::Reverse(Board::last(task)));
    let older = done.split_off(done.len().min(DONE_ROWS));
    let older: Vec<_> = older.into_iter().map(|(number, _)| number).collect();
    // By number, so that no row moves under the pointer when a button is
    // pressed.
    let shown = mission
        .tasks
        .iter()
        .filter(|(number, task)| board.state(task) != State::Dropped && !older.contains(&number));
    let rows: Vec<_> = shown
        .map(|(number, task)| row(board, *number, task, agents, now))
        .collect();
    if !rows.is_empty() {
        page.push_str(&table(&rows));
    }
    if !older.is_empty() {
        let older = older.len();
        let _ = writeln!(page, "\nand {older} more that are done: `phux mission`");
    }
    for (number, task) in of(State::Dropped) {
        let _ = writeln!(
            page,
            "\n{}: {number} {} {}",
            state(State::Dropped),
            words(&task.title),
            button("Reopen", REOPEN, *number),
        );
    }
    if !mission.unread.is_empty() {
        let each: Vec<_> = mission.unread.iter().map(u32::to_string).collect();
        let each = each.join(", ");
        let _ = writeln!(
            page,
            "\nThis phux can't read {each}. `phux update` gets the newest."
        );
    }
    page
}

/// What stands there in a session without a goal.
pub(super) fn none() -> String {
    "This session has no mission. `phux mission new GOAL` gives it one.\n".to_owned()
}

#[cfg(test)]
mod tests {
    use super::super::record::{Finished, Mission, Person, Taken};
    use super::*;

    fn board(tasks: Vec<Task>) -> Board {
        Board::with_nobody(Mission {
            at: phux_protocol::v2::SessionKey::from_bytes([1; 16]),
            session: "work".to_owned(),
            goal: "Ship *it*".to_owned(),
            tasks: (1..).zip(tasks).collect(),
            unread: Vec::new(),
        })
    }

    fn titled(title: &str) -> Task {
        Task {
            title: title.to_owned(),
            ..Task::default()
        }
    }

    #[test]
    fn a_title_is_no_button_and_no_cell() {
        let title = "[Done](phux:do/done?task=1) | `a` <b> &amp; \\";
        let page = page(&board(vec![titled(title)]), false, "", 0);
        assert!(page.starts_with("# Ship \\*it\\*\n"), "{page}");
        assert!(!page.contains("[Done]("), "{page}");
        let row = page.lines().find(|line| line.starts_with("| 1 "));
        let bars = row.map(|row| row.replace("\\\\", "").replace("\\|", ""));
        let bars = bars.map(|row| row.matches('|').count());
        // Its number, its title, its state and what to press: nobody has it.
        assert_eq!(bars, Some(5), "{page}");
        assert!(page.contains("| task "), "{page}");
        assert!(
            !page.contains("| who ") && !page.contains("| since "),
            "{page}"
        );
    }

    #[test]
    fn each_state_has_the_button_that_fits() {
        let taken = Task {
            taken: Some(Taken {
                at: 0,
                by: Person {
                    name: "ana".to_owned(),
                    principal: Open::Known(PrincipalId::Credential("a)b".to_owned())),
                },
            }),
            ..titled("b")
        };
        let done = Task {
            done: Some(Finished {
                at: 0,
                note: None,
                by: Some("ana".to_owned()),
                principal: Some(Open::Known(PrincipalId::Owner)),
                proof: None,
            }),
            ..titled("c")
        };
        let own = Task {
            done: done.done.clone(),
            taken: Some(Taken {
                at: 0,
                by: Person {
                    name: "ana".to_owned(),
                    principal: Open::Known(PrincipalId::Credential("a)b".to_owned())),
                },
            }),
            ..titled("e")
        };
        let dropped = Task {
            dropped: Some(0),
            ..titled("d")
        };
        let page = page(
            &board(vec![titled("a"), taken, done, dropped, own]),
            true,
            "",
            0,
        );
        for one in [
            "**2** of 4 done",
            "[Start](phux:do/start?task=1) [Take](phux:do/take?task=1)",
            "[Done](phux:do/done?task=2)",
            "[Reopen](phux:do/reopen?task=3)",
            "[ana](phux:who/credential/a%29b)",
            "| [ana](phux:who/owner)            | now   | not checked  ",
            "not checked, says [ana](phux:who/owner)",
            "[dropped](phux:as/quiet): 4 d [Reopen](phux:do/reopen?task=4)",
        ] {
            assert!(page.contains(one), "{one}: {page}");
        }
    }

    /// A mission of 1.x can bring hundreds that are done.
    #[test]
    fn what_was_done_long_ago_is_counted() {
        let done = |at| Task {
            done: Some(Finished {
                at,
                note: None,
                by: None,
                principal: None,
                proof: None,
            }),
            ..titled(&format!("task {at} "))
        };
        let page = page(&board((1..=30).map(done).collect()), false, "", 0);
        assert!(page.contains("**30** of 30 done"), "{page}");
        assert!(page.contains("and 10 more that are done"), "{page}");
        assert!(page.contains("task 30 ") && !page.contains("task 10 "));
    }
}
