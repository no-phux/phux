//! A server that works for a long time takes no more than it did at first.
//! `just soak-two 60` runs it for that many minutes.

use std::error::Error;
use std::fs::{read_dir, read_to_string};
use std::path::Path;
use std::time::{Duration, Instant};

use phux_client_core::blocks::{OpenTab, Request};

use crate::cli::{phux, shows, with};
use crate::client::Client;
use crate::life::{command, made, session};
use crate::server::{Server, until};

type Tested<T = ()> = Result<T, Box<dyn Error>>;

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

/// What it takes, each of which may not rise.
#[derive(Debug, Default)]
struct Takes {
    kilobytes: u64,
    files: u64,
    threads: u64,
    on_disk: u64,
    key: Duration,
}

fn size(dir: &Path) -> std::io::Result<u64> {
    let mut all = 0;
    for entry in read_dir(dir)? {
        let entry = entry?;
        // One that goes away meanwhile takes nothing.
        all += match entry.metadata() {
            Ok(it) if it.is_dir() => size(&entry.path())?,
            Ok(it) => it.len(),
            Err(_) => 0,
        };
    }
    Ok(all)
}

fn takes(server: &Server, key: Duration) -> Tested<Takes> {
    let proc = Path::new("/proc").join(server.pid().to_string());
    let of = |file: &str, name: &str| -> Tested<u64> {
        let all = read_to_string(proc.join(file))?;
        let line = all.lines().find_map(|line| line.strip_prefix(name));
        let number = line.and_then(|line| line.split_whitespace().next());
        Ok(number.ok_or("it is not said")?.parse()?)
    };
    Ok(Takes {
        kilobytes: of("smaps_rollup", "Pss:")?,
        files: read_dir(proc.join("fd"))?.count() as u64,
        threads: of("status", "Threads:")?,
        on_disk: size(&server.dir())?,
        key,
    })
}

/// Someone comes, types into `full`, opens a block, closes it and goes. Gives
/// how long the key took.
fn visit(server: &Server, full: &str, turn: u32) -> Duration {
    let size = (80 + 20 * (turn % 5), 24 + 8 * (turn % 4));
    let mut client = Client::new(&server.socket());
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
    phux(server, &["send-keys", full, "a word "]).ok();
    phux(server, &["ls", "--json"]).ok();
    phux(server, &["snapshot", "--scrollback", full]).ok();
    phux(server, &["kill", "--yes", &format!("visit {turn}")]).ok();
    key
}

/// The middle one, so that one bad moment of the computer does not count.
fn usual(all: &[Takes], of: impl Fn(&Takes) -> u64) -> u64 {
    let mut all: Vec<_> = all.iter().map(of).collect();
    all.sort_unstable();
    all[all.len() / 2]
}

#[test]
#[ignore = "just soak-two"]
fn nothing_rises() -> Tested {
    let minutes: u64 = std::env::var("SOAK_MINUTES")?.parse()?;
    let all = Duration::from_secs(60 * minutes);
    let server = Server::new();
    let full = with(&server, "work", &["/bin/sh", "-c", FULL]);
    for nth in 1..60 {
        let script = if nth <= AGENTS { AGENT } else { FULL };
        let spawn = ["spawn", "--session", "work", "--", "/bin/sh", "-c", script];
        phux(&server, &spawn).ok();
    }
    shows(&server, &full, "ready");

    let (start, mut upgrades, mut saw) = (Instant::now(), 0, Vec::new());
    for turn in 0.. {
        if start.elapsed() > all {
            break;
        }
        until("the next visit is due", || {
            (start.elapsed() >= EVERY * turn).then_some(())
        });
        let key = visit(&server, &full, turn);
        saw.push(takes(&server, key)?);
        if upgrades < UPGRADES && start.elapsed() > all * (upgrades + 1) / (UPGRADES + 1) {
            phux(&server, &["upgrade"]).ok();
            upgrades += 1;
        }
    }
    assert_eq!(upgrades, UPGRADES);
    // At first the old lines are still coming in.
    let part = saw.len() / 4;
    let (first, last) = (&saw[part..2 * part], &saw[3 * part..]);
    let rises = |what, of: fn(&Takes) -> u64, room: u64| {
        let (first, last) = (usual(first, of), usual(last, of));
        let most = first + first / 5 + room;
        (last > most).then(|| format!("{what}: {first}, then {last}"))
    };
    let rises: Vec<_> = [
        rises("kilobytes", |it| it.kilobytes, 16 << 10),
        rises("files", |it| it.files, 8),
        rises("threads", |it| it.threads, 8),
        // The store remembers for days which sessions there were.
        rises(
            "bytes on disk",
            |it| it.on_disk,
            (8 << 20) + 2048 * saw.len() as u64,
        ),
        rises(
            "ms for a key",
            |it| u64::from(it.key.subsec_millis()) + 1000 * it.key.as_secs(),
            20,
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    assert!(rises.is_empty(), "{rises:#?}");
    Ok(())
}
