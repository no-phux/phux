//! A server that works for a long time takes no more than it did at first, nor
//! do the terminal client and the program that has its pages.
//! `just soak-two 60` runs it for that many minutes. `SOAK_SERVER` and
//! `SOAK_CLIENTS` name another phux for either side.

mod company;

use std::error::Error;
use std::fs::{read_dir, read_to_string};
use std::path::Path;
use std::time::{Duration, Instant};

use phux_client_core::blocks::{OpenTab, Request};

use crate::client::Client;
use crate::life::{command, made, session};
use crate::line::Computer;
use crate::server::until;
use company::Company;

type Tested<T = ()> = Result<T, Box<dyn Error>>;

const TERMINALS: usize = 60;
const AGENTS: usize = 45;
/// It is replaced this often while it runs.
const UPGRADES: u32 = 8;
/// A visit leaves at most five receipts, and one caller may leave 9,000 in two
/// hours (`phux_core::block::Busy`).
const EVERY: Duration = Duration::from_secs(5);
/// What prints as an agent does: a title, lines in colors, and a new page.
const AGENT: &str = r"n=0; while :; do n=$((n+1))
printf '\033]2;task %d\007\033[3%dm* step %d\033[0m reads some file\n' $((n/40)) $((n%8)) $n
test $((n%25)) = 0 && printf '\033[2J\033[H== page %d ==\n' $n; sleep .4; done";
/// Full of old lines, and it says what is typed.
const FULL: &str = "seq 20000; stty raw -echo; printf ready; exec cat";

/// What a program takes, none of which may rise.
#[derive(Debug, Default)]
struct Takes {
    kilobytes: u64,
    files: u64,
    threads: u64,
}

impl Takes {
    fn now(pid: u32) -> Tested<Self> {
        let proc = Path::new("/proc").join(pid.to_string());
        let of = |file: &str, name: &str| -> Tested<u64> {
            let all = read_to_string(proc.join(file))?;
            let line = all.lines().find_map(|line| line.strip_prefix(name));
            let number = line.and_then(|line| line.split_whitespace().next());
            Ok(number.ok_or("it is not said")?.parse()?)
        };
        Ok(Self {
            kilobytes: of("smaps_rollup", "Pss:")?,
            files: read_dir(proc.join("fd"))?.count() as u64,
            threads: of("status", "Threads:")?,
        })
    }
}

/// What there was at one time, in this order: the server, the program that has
/// the pages and the terminal client; a key of a client, at the terminal, on
/// the phone, on the page more than on a new one, and on the new one.
#[derive(Debug)]
struct Turn {
    takes: [Takes; 3],
    on_disk: u64,
    keys: [Duration; 5],
}

fn size(dir: &Path) -> std::io::Result<u64> {
    let mut all = 0;
    for entry in read_dir(dir)? {
        let entry = entry?;
        // One that goes away meanwhile takes nothing.
        all += match entry.metadata() {
            // What browsers keep is theirs.
            Ok(_) if entry.file_name() == "pages" => 0,
            Ok(it) if it.is_dir() => size(&entry.path())?,
            Ok(it) => it.len(),
            Err(_) => 0,
        };
    }
    Ok(all)
}

/// Someone comes, types into `full`, opens a block, closes it and goes. Gives
/// how long the key took.
fn visit(here: &Computer, full: &str, turn: u32) -> Tested<Duration> {
    let size = (80 + 20 * (turn % 5), 24 + 8 * (turn % 4));
    let mut client = Client::new(&here.socket());
    let own = session(&mut client, &format!("visit {turn}"));
    let opening = command(&["/bin/sh", "-c", FULL]);
    let block = made(&client.done(&Request::open_tab(own, None, &OpenTab::of(opening))));
    let view = client.open_view(block, Some(size));
    client.shows(view, "ready");
    let typed = Instant::now();
    client.type_in(view, "@");
    // A picture has more than words between the two.
    client.shows(view, "@");
    let key = typed.elapsed();
    here.does(&["send-keys", full, "a word "])?;
    here.does(&["ls", "--json"])?;
    here.does(&["snapshot", "--scrollback", full])?;
    here.does(&["kill", "--yes", &format!("visit {turn}")])?;
    Ok(key)
}

/// The middle one, so that one bad moment of the computer does not count.
fn usual(all: &[Turn], of: impl Fn(&Turn) -> u64) -> u64 {
    let mut all: Vec<_> = all.iter().map(of).collect();
    all.sort_unstable();
    all[all.len() / 2]
}

#[test]
#[ignore = "just soak-two"]
#[expect(clippy::print_stdout, reason = "what it counted is its result")]
fn nothing_rises() -> Tested {
    let minutes: u64 = std::env::var("SOAK_MINUTES")?.parse()?;
    let all = Duration::from_secs(60 * minutes);
    let mut all_day = Company::new()?;
    let here = all_day.here();
    let new = ["new", "--json", "-s", "full", "--", "/bin/sh", "-c", FULL];
    let full = format!("@{}", here.phux(&new)?.json()["terminal_id"]);
    for nth in 1..TERMINALS {
        let script = if nth <= AGENTS { AGENT } else { FULL };
        let spawn = ["spawn", "--session", "work", "--", "/bin/sh", "-c", script];
        here.does(&spawn)?;
    }
    until("old lines", || {
        let said = here.phux(&["snapshot", &full]).ok()?;
        said.out.contains("ready").then_some(())
    });

    let (start, mut upgrades, mut saw) = (Instant::now(), 0, Vec::new());
    for turn in 0.. {
        if start.elapsed() > all {
            break;
        }
        std::thread::sleep((EVERY * turn).saturating_sub(start.elapsed()));
        let [longer, on_a_new_one] = all_day.on_the_page();
        let keys = [
            visit(all_day.here(), &full, turn)?,
            all_day.at_the_terminal(turn),
            all_day.on_the_phone()?,
            longer,
            on_a_new_one,
        ];
        saw.push(Turn {
            takes: [
                Takes::now(all_day.server())?,
                Takes::now(all_day.pages()?)?,
                Takes::now(all_day.draws())?,
            ],
            on_disk: size(&all_day.here().home.path().join("state"))?,
            keys,
        });
        if upgrades < UPGRADES && start.elapsed() > all * (upgrades + 1) / (UPGRADES + 1) {
            all_day.upgrade()?;
            upgrades += 1;
        }
    }
    all_day.ends()?;
    assert_eq!(upgrades, UPGRADES);
    // At first the old lines are still coming in.
    let part = saw.len() / 4;
    let (first, last) = (&saw[part..2 * part], &saw[3 * part..]);
    let mut rises = Vec::new();
    let mut look = |what: String, of: &dyn Fn(&Turn) -> u64, room: u64| {
        let (first, last) = (usual(first, of), usual(last, of));
        let all: Vec<_> = saw
            .chunks(part.div_ceil(2))
            .map(|some| usual(some, of))
            .collect();
        println!("{what}: {all:?}");
        if last > first + first / 5 + room {
            rises.push(what);
        }
    };
    for (nth, who) in ["the server", "its pages", "the terminal client"]
        .iter()
        .enumerate()
    {
        let of = |of: fn(&Takes) -> u64| move |turn: &Turn| of(&turn.takes[nth]);
        look(
            format!("kilobytes of {who}"),
            &of(|it| it.kilobytes),
            16 << 10,
        );
        look(format!("files of {who}"), &of(|it| it.files), 8);
        look(format!("threads of {who}"), &of(|it| it.threads), 8);
    }
    // The store remembers for days which sessions there were.
    let room = (8 << 20) + 2048 * saw.len() as u64;
    look("bytes on disk".to_owned(), &|it| it.on_disk, room);
    let keys = [
        "of a client",
        "at the terminal",
        "on the phone",
        "on the page, more than on a new one",
        "on a new page",
    ];
    for (nth, whose) in keys.iter().enumerate() {
        let ms = |turn: &Turn| u64::try_from(turn.keys[nth].as_millis()).unwrap_or(u64::MAX);
        // A new page's is only said: it is the computer's as much as phux's.
        let room = if nth == 4 { u64::MAX / 2 } else { 20 };
        look(format!("ms for a key {whose}"), &ms, room);
    }
    assert!(rises.is_empty(), "{rises:#?}");
    Ok(())
}
