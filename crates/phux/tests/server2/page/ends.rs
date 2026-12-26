//! What becomes of pages when what holds them ends, and of answers that are too
//! large.

use std::path::PathBuf;

use super::*;
use crate::cli::phux_command;

/// What it says of itself is larger than any line may be.
pub(super) const LONG: &str = "<!doctype html><title>empty</title><body><script>\
    for (let n = 0; n < 20000; n++) document.body.append(\
    Object.assign(document.createElement('p'), {textContent: 'paragraph ' + n}));\
    document.title = 'long'</script>";

/// Where each page of this server has its profile.
fn profiles(server: &Server) -> Vec<PathBuf> {
    let all = std::fs::read_dir(server.dir().join("pages")).unwrap();
    let all = all.map(|one| one.unwrap().path());
    all.filter(|path| path.is_dir()).collect()
}

impl Here {
    /// End the program that has the pages as nobody would, with SIGKILL.
    fn lose_pages(&mut self) {
        self._pages.0.kill().unwrap();
        self._pages.0.wait().unwrap();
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
    here.lose_pages();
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
    let opened: Vec<_> = std::thread::scope(|all| {
        let all: Vec<_> = (0..3).map(|_| all.spawn(|| phux(server, &spawn))).collect();
        all.into_iter().map(|one| one.join().unwrap()).collect()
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

/// As a terminal does. A tile is left that says that it ended.
#[test]
#[ignore = "needs a browser, named by CHROME"]
fn pages_end_with_a_server_that_stops() {
    let mut here = Here::new();
    let page = here.open("one");
    says(&mut here.client, page, "empty");
    assert!(here.server.end().success());
    until("its browser ends", || {
        profiles(&here.server).is_empty().then_some(())
    });
    here.server.again();
    here.join();
    here.client.until("it ended", |client| {
        state(client, page) == Some(RunState::Ended)
    });
}

/// Ended by the system, they take their browsers and profiles along.
#[test]
#[ignore = "needs a browser, named by CHROME"]
fn pages_end_with_what_holds_them() {
    let mut here = Here::new();
    let page = here.open("one");
    says(&mut here.client, page, "empty");
    crate::server::tell(&here._pages.0, libc::SIGTERM);
    let ended = until("it ends", || here._pages.0.try_wait().unwrap());
    assert!(ended.success(), "{ended}");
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

/// Nothing is started there from here. Whoever asks reads what to do.
#[test]
fn a_page_on_another_computer_needs_its_program_there() {
    let server = Server::new();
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
    assert_eq!(said.status.code(), Some(2), "{err}");
    assert!(err.contains("is not here to start it"), "{err}");
    assert!(err.contains("on the computer of that server"), "{err}");
    assert!(!server.dir().join("pages").exists());
}
