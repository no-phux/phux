//! What a pane's program writes and is told while its server becomes another
//! program: every line there once and in order, a character or an escape
//! sequence that was cut in two whole, every key and paste once, and an answer
//! to every question that it asks of the terminal.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::common::eventually;

/// One server, by what the test does to it.
pub struct Crossing<'a> {
    /// Makes the running server another program, and returns when it answers.
    pub upgrade: &'a dyn Fn(),
    /// All rows of the pane that [`counts`] runs in, history first.
    pub rows: &'a dyn Fn() -> String,
    /// Types lines into the pane that [`listens`] runs in, or pastes them when
    /// they are many, and says whether that was taken.
    pub types: &'a (dyn Fn(&str) -> bool + Sync),
}

/// Rounds, each with one upgrade.
const ROUNDS: u32 = 10;
const SOON: Duration = Duration::from_secs(30);

/// Rows of history that the pane of [`counts`] has to keep, at least.
const MOST: u32 = 40_000;

/// Counts in each round from its `go` to its `stop`, in odd rounds without a
/// pause up to [`MOST`]. Most of a line is a character and escape sequences, for
/// a cut to hit.
pub fn counts(dir: &Path) -> String {
    format!(
        r"cd '{}'; r=0
while r=$((r+1)); until test -e go$r; do sleep .01; done; n=0; printf '\033[H\033[2J\033[3J'; do
  until test -e stop$r; do
    test $n -ge {MOST} && sleep .01 && continue
    n=$((n+1)); printf 'L%d \033[1;31mé\033[0m\033[4mé\033[0m\n' $n
    test $((r%2)) = 0 && sleep .002
  done; echo $n >new; mv new last$r
done",
        dir.display()
    )
}

/// Asks where the cursor is, again and again. The place is another each time,
/// and what is told of the wrong one or of none is kept. A program for bash.
pub fn asks(dir: &Path) -> String {
    format!(
        r#"cd '{}'; stty -icanon -echo; n=0; while :; do n=$((n+1)); at=$((n%70+2))
  printf '\r\033[%dC\033[6n' $((at-1)); IFS= read -rsd R -t 20 told
  case $told in *"["*";$at") ;; *) echo "$n at $at: ${{told#?}}" >>wrong ;; esac
  echo $n >new.asked; mv new.asked asked; sleep .001
done"#,
        dir.display()
    )
}

/// Keeps each line that is typed.
pub fn listens(dir: &Path) -> String {
    format!("exec cat >'{}'", dir.join("typed").display())
}

/// `dir` is the one that the three programs were given.
pub fn nothing_is_lost(server: &Crossing<'_>, dir: &Path) {
    let over = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let typist = scope.spawn(|| {
            let mut typed = Vec::new();
            while !over.load(Ordering::Relaxed) {
                let n = typed.len();
                // Each fourth is a paste, longer than a terminal takes at once.
                let more = if n % 4 == 3 { 1500 } else { 1 };
                let lines: Vec<_> = (0..more).map(|line| format!("key{n}.{line}")).collect();
                let taken = (server.types)(&lines.join("\n"));
                typed.push((lines, taken));
            }
            typed
        });
        let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for round in 1..=ROUNDS {
                every_line_is_there(server, dir, round);
            }
        }));
        over.store(true, Ordering::Relaxed);
        let typed = typist.join().expect("typist");
        checked.unwrap_or_else(|why| std::panic::resume_unwind(why));
        every_word_is_there(&typed, &dir.join("typed"));
        every_question_is_answered(dir);
    });
}

fn every_line_is_there(server: &Crossing<'_>, dir: &Path, round: u32) {
    let file = |name: &str| dir.join(format!("{name}{round}"));
    let touch = |name: &str| std::fs::write(file(name), "").expect("touch");
    touch("go");
    (server.upgrade)();
    touch("stop");
    let last = number(&file("last"));
    let mut rows = String::new();
    let line = |n: u64| format!("L{n} éé");
    let came = eventually(SOON, || {
        rows = (server.rows)();
        rows.lines().any(|row| row.trim_end() == line(last))
    });
    let mut rows = rows
        .lines()
        .map(str::trim_end)
        .filter(|row| !row.is_empty());
    assert!(
        came,
        "round {round}: line {last} never came: {:?}",
        rows.next_back()
    );
    for n in 1..=last {
        let row = rows.next().unwrap_or_default();
        assert_eq!(row, line(n), "round {round}, of {last}");
    }
    assert_eq!(rows.next(), None, "round {round}");
}

fn number(file: &PathBuf) -> u64 {
    let mut number = None;
    assert!(
        eventually(SOON, || {
            let text = std::fs::read_to_string(file).unwrap_or_default();
            number = text.trim().parse().ok();
            number.is_some()
        }),
        "{}",
        file.display()
    );
    number.unwrap_or_default()
}

/// What was not taken may be missing, but is never there twice either.
fn every_word_is_there(typed: &[(Vec<String>, bool)], file: &Path) {
    let mut got = String::new();
    let last = typed.iter().rfind(|(_, taken)| *taken);
    let last = last.expect("something was taken");
    eventually(SOON, || {
        got = std::fs::read_to_string(file).unwrap_or_default();
        got.lines().next_back() == last.0.last().map(String::as_str)
    });
    let mut got = got.lines().map(str::trim_end).peekable();
    let words = typed
        .iter()
        .flat_map(|(words, taken)| words.iter().map(move |word| (word, *taken)));
    for (word, taken) in words {
        let came = got.next_if(|next| *next == word.as_str()).is_some();
        assert!(came || !taken, "{word} was taken; next is {:?}", got.peek());
    }
    assert_eq!(got.next(), None, "more than was typed");
}

fn every_question_is_answered(dir: &Path) {
    // One that is asked now is answered, too, so the last upgrade is behind it.
    let asked = number(&dir.join("asked"));
    assert!(eventually(SOON, || number(&dir.join("asked")) > asked + 1));
    let wrong = std::fs::read_to_string(dir.join("wrong")).unwrap_or_default();
    assert!(
        wrong.is_empty() && asked > 100,
        "{asked} asked, wrong: {wrong}"
    );
}
