//! What becomes of pages when what holds them ends, and of answers that are too
//! large.

use std::path::PathBuf;

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use phux_server::server::{Maker, SOCKET, serve};
use tokio_util::sync::CancellationToken;

use super::*;
use crate::cli::phux_command;
use crate::server::{in_this_thread, plain, runs};

/// What it says of itself is larger than any line may be.
pub(super) const LONG: &str = "<!doctype html><title>empty</title><body><script>\
    for (let n = 0; n < 20000; n++) document.body.append(\
    Object.assign(document.createElement('p'), {textContent: 'paragraph ' + n}));\
    document.title = 'long'</script>";

/// Where each page of this server has its profile.
fn profiles(server: &Server) -> Vec<PathBuf> {
    let all = std::fs::read_dir(server.beside("pages")).unwrap();
    let all = all.map(|one| one.unwrap().path());
    all.filter(|path| path.is_dir()).collect()
}

/// The program that this server started to have the pages.
pub fn maker(server: u32) -> Option<u32> {
    let makes = |(pid, what): (u32, String)| what.ends_with("creator page").then_some(pid);
    children(server).into_iter().find_map(makes)
}

fn tell(pid: u32, signal: Signal) -> nix::Result<()> {
    kill(Pid::from_raw(i32::try_from(pid).unwrap()), signal)
}

/// End the program that has the pages as nobody would. Without pages it may
/// have just ended by itself.
pub fn lose(maker: u32) {
    let _ = tell(maker, Signal::SIGKILL);
    until("it is gone", || (!runs(maker)).then_some(()));
}

impl Here {
    /// End the server as a person does, and with it the pages. Then what had
    /// them, too.
    fn end(&mut self) {
        let maker = maker(self.server.pid()).unwrap();
        assert!(self.server.end().success());
        until("its browser ends", || {
            profiles(&self.server).is_empty().then_some(())
        });
        lose(maker);
    }
}

/// Each command finds nobody who makes pages and starts one.
#[test]
#[ignore = "needs a browser, named by CHROME"]
fn pages_that_are_opened_at_once_all_stay() {
    let mut here = Here::new();
    let before = here.open("one");
    says(&mut here.client, before, "empty");
    let left = profiles(&here.server);
    assert_eq!(left.len(), 1);
    lose(maker(here.server.pid()).unwrap());
    assert_eq!(profiles(&here.server), left, "it had no time to tidy up");

    let one = format!("{}one", here.site);
    let spawn = [
        "spawn",
        "--json",
        "--session",
        "work",
        "--app",
        "chrome",
        "--browser",
        &one,
    ];
    let server = &here.server;
    let opened = std::thread::scope(|all| {
        let all = [(); 3].map(|()| all.spawn(|| phux(server, &spawn)));
        all.map(|one| one.join().unwrap())
    });
    let pages: Vec<_> = opened
        .iter()
        .map(|said| format!("@{}", said.json()["terminal_id"]))
        .collect();
    let has_a_field = |page: &str| {
        let tree = phux(server, &["agent", "tree", "snapshot", page, "--json"]);
        tree.code == Some(0) && tree.out.contains("textbox")
    };
    for page in &pages {
        until("the page", || has_a_field(page).then_some(()));
    }
    // One that comes last gives up after those that were not needed either.
    let mut last = Pages::new(server.home.path(), &server.socket());
    let ended = until("it gives up", || last.0.try_wait().unwrap());
    assert!(ended.success(), "{ended}");
    for page in &pages {
        assert!(has_a_field(page), "{page} is gone");
    }
    let now = profiles(server);
    assert_eq!(now.len(), 3, "{now:?}");
    assert!(
        !now.contains(&left[0]),
        "what somebody was signed in to is left"
    );
}

/// This server brings nothing back by itself. Whoever shows the page asks for
/// that and knows nothing of pages. The program that has them is long gone.
#[test]
#[ignore = "needs a browser, named by CHROME"]
fn a_page_that_ended_runs_again_when_its_program_is_gone() {
    let mut here = Here::new();
    let left_ended = format!("{}[restore]\non-start = false\n", shown_by_chrome());
    configure(here.server.home.path(), &left_ended).unwrap();
    let page = here.open("one");
    says(&mut here.client, page, "empty");
    for by_command in [false, true] {
        here.end();
        here.server.again();
        here.join();
        here.client.until("it ended", |client| {
            state(client, page) == Some(RunState::Ended)
        });
        let view = here.client.mirror.view().unwrap();
        let block = view.block(page).unwrap();
        if by_command {
            let page = format!("@{}", block.alias.0);
            let said = phux(&here.server, &["relaunch", &page]);
            assert_eq!(said.code, Some(0), "{said:?}");
        } else {
            let again = Request::run_again(page, block.revision, None);
            let operation = OperationId::from_bytes(rand_bytes());
            here.client.apply(operation, &again).unwrap();
        }
        says(&mut here.client, page, "empty");
        here.client.until("it runs", |client| {
            state(client, page) == Some(RunState::Running)
        });
    }
}

/// Whoever says yes reads where it goes on, and there it does.
#[test]
#[ignore = "needs a browser, named by CHROME"]
fn a_page_starts_where_its_owner_read() {
    let mut here = Here::new();
    let left_ended = format!("{}[restore]\non-start = false\n", shown_by_chrome());
    configure(here.server.home.path(), &left_ended).unwrap();
    let page = here.open("one");
    says(&mut here.client, page, "empty");
    let (first, last) = (
        format!("{}one", here.site),
        format!("{}held?a=b", here.site),
    );
    call(&mut here.client, page, "navigate", &json!({"url": last})).unwrap();
    says(&mut here.client, page, "nothing");
    here.end();
    here.server.again();
    here.join();
    here.client.until("it ended", |client| {
        state(client, page) == Some(RunState::Ended)
    });
    let read = crate::goes_on::review(&mut here.client, page).unwrap();
    let whole = read.whole.unwrap();
    let lines: Vec<_> = whole.lines().collect();
    assert_eq!(lines[0], last);
    assert!(lines[1].ends_with(&first), "{whole}");
    let yes = Request::run_reviewed(
        page,
        phux_core::Revision(read.revision.0),
        read.options_digest,
    );
    here.client.done(&yes);
    says(&mut here.client, page, "nothing");
}

/// Ended by the system, they take their browsers and profiles along.
#[test]
#[ignore = "needs a browser, named by CHROME"]
fn pages_end_with_what_holds_them() {
    let mut here = Here::new();
    let page = here.open("one");
    says(&mut here.client, page, "empty");
    let maker = maker(here.server.pid()).unwrap();
    tell(maker, Signal::SIGTERM).unwrap();
    until("it ends", || (!runs(maker)).then_some(()));
    assert_eq!(profiles(&here.server), Vec::<PathBuf>::new());
}

#[test]
#[ignore = "needs a browser, named by CHROME"]
fn what_is_too_large_to_send_is_refused_in_words() {
    let mut here = Here::new();
    let page = here.open("long");
    says(&mut here.client, page, "long");
    let page = format!(
        "@{}",
        here.client
            .mirror
            .view()
            .unwrap()
            .block(page)
            .unwrap()
            .alias
            .0
    );
    let said = phux(&here.server, &["agent", "tree", "snapshot", &page]);
    let start = said.out.get(..200).unwrap_or(&said.out);
    assert!(
        said.err.contains("too large to send"),
        "{start} {}",
        said.err
    );
}

/// The server there starts what makes it. Whoever asks starts nothing.
#[test]
fn a_page_opens_on_another_computer() {
    let server = Server::new();
    set_browser(server.home.path(), &no_browser());
    let shell = with(&server, "work", &["cat"]);
    let page = ["spawn", "--target", &shell, "--app", "chrome"];
    let said = phux_command(server.home.path(), &server.socket())
        // As in a terminal that shows a session of another computer.
        .env("PHUX_WAY", server.socket())
        .args(page)
        .args(["--browser", "http://a.invalid/"])
        .output()
        .unwrap();
    let err = String::from_utf8(said.stderr).unwrap();
    // What makes pages was there, and found no browser.
    assert!(err.contains("there is no /no/such/browser"), "{err}");
    assert!(server.beside("pages").exists());
}

/// The programs that this server is the parent of, with what `ps` says of each.
pub fn children(server: u32) -> Vec<(u32, String)> {
    let said = Command::new("ps")
        .args(["-axo", "pid=,ppid=,stat=,args="])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&said.stdout).into_owned();
    let own = server.to_string();
    let rows = said.lines().filter_map(|line| {
        let mut words = line.split_whitespace();
        let (pid, parent) = (words.next()?.parse().ok()?, words.next()?);
        (parent == own).then(|| (pid, words.collect::<Vec<_>>().join(" ")))
    });
    rows.collect()
}

/// Nobody else can: it would stay in the list of processes until the server
/// ends.
#[test]
fn a_program_that_the_server_started_is_buried_after_an_upgrade() {
    let server = Server::new();
    set_browser(server.home.path(), &no_browser());
    with(&server, "work", &["cat"]);
    let page = ["spawn", "--app", "chrome", "--browser", "http://a.invalid/"];
    let _ = phux(&server, &page);
    let maker = maker(server.pid()).unwrap();
    assert_eq!(phux(&server, &["upgrade"]).code, Some(0));
    tell(maker, Signal::SIGTERM).unwrap();
    until("it is gone", || {
        let left = children(server.pid());
        (!left.iter().any(|(pid, _)| *pid == maker)).then_some(())
    });
}

/// What nobody here has a program for is somebody else's to start.
#[test]
fn whoever_asks_for_what_nobody_makes_reads_what_to_do() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("two");
    let stop = CancellationToken::new();
    let _stops = stop.clone().drop_guard();
    let mut config = plain(dir.clone(), stop);
    // This program knows no such flag.
    let ends = vec!["phux".into(), "--no-such-flag".into()];
    config.programs = vec![Maker::new("acme.ends".parse().unwrap(), ends)];
    std::thread::spawn(move || in_this_thread(serve(config)).unwrap());
    let mut client = Client::new(&dir.join(SOCKET));
    let work = session(&mut client, "work");
    for (creator, says) in [
        ("acme.board", "Start the program that makes it"),
        ("acme.ends", "was started and ended at once"),
    ] {
        let mut opening = opening("http://a.invalid/");
        opening.block.made_by.creator = creator.parse().unwrap();
        let open = Request::open_tab(work, None, &OpenTab::of(opening));
        let no = client.apply(OperationId::from_bytes(rand_bytes()), &open);
        let no = no.unwrap_err();
        assert_eq!(no.refusal.unwrap().reason, "creator_away");
        assert!(no.message.contains(says), "{}", no.message);
    }
}
