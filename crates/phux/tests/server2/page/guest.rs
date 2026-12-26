//! Somebody who is not the owner opens pages and types into them.

use std::sync::Arc;

use phux_core::block::RunState;
use phux_creator_kit::toy::Echo;
use phux_protocol::v2::client::Hello;
use phux_server::policy::testing::{is_a_guest, parse_scopes, scoped_grant};
use phux_server::server2::{JUDGES_WITHIN, SOCKET};
use tokio_util::sync::CancellationToken;

use super::*;
use crate::server::run;

/// It says which of its frames ran. One is nowhere on the web.
pub const FRAMES: &str = "<!doctype html><title>frames</title><script>\
    let ran = []; onmessage = e => { ran.push(e.data); document.title = 'ran ' + ran.sort() }</script>\
    <iframe src=\"data:text/html,<script>parent.postMessage('data', '*')</script>\"></iframe>\
    <iframe src='/inner'></iframe>\
    <button style='position:fixed;left:0;top:0;width:100px;height:100px' \
    onclick=\"window.open('/window')\">new</button>";
/// Its other frame, which takes its time.
pub const INNER: &str = "<script>setTimeout(() => parent.postMessage('web', '*'), 500)</script>";

/// A server in this program, which lets in whom the test says.
struct Host {
    home: tempfile::TempDir,
    stop: CancellationToken,
    thread: Option<std::thread::JoinHandle<()>>,
    _pages: Pages,
    owner: Client,
    session: SessionKey,
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop.cancel();
        if let Some(thread) = self.thread.take() {
            let ended = thread.join();
            assert!(ended.is_ok() || std::thread::panicking());
        }
    }
}

impl Host {
    fn new(set: impl FnOnce(&Path)) -> Self {
        let home = tempfile::tempdir().unwrap();
        set(home.path());
        let stop = CancellationToken::new();
        let (dir, stops) = (home.path().join("two"), stop.clone());
        let echo = Arc::new(Echo::default());
        let thread = std::thread::spawn(move || run(dir, echo, stops, JUDGES_WITHIN));
        let socket = home.path().join("two").join(SOCKET);
        let mut owner = Client::new(&socket);
        let session = session(&mut owner, "work");
        let pages = Pages::new(home.path(), &socket);
        Self {
            home,
            stop,
            thread: Some(thread),
            _pages: pages,
            owner,
            session,
        }
    }

    /// One who may arrange the session, and what else `more` says.
    fn guest(&self, name: &str, more: &[&str]) -> Client {
        let here = format!(
            "inventory,observe,create,bind,organize@session:{}",
            self.session
        );
        let scopes: Vec<_> = std::iter::once(&*here)
            .chain(more.iter().copied())
            .collect();
        // Every server of this process hears of it.
        let name = format!("{name} of {}", self.session);
        is_a_guest(&name, scoped_grant(&parse_scopes(&scopes), None).unwrap());
        let socket = self.home.path().join("two").join(SOCKET);
        let mut guest = Client::greets(&socket, Hello::new(&*name));
        guest.watch(self.session);
        guest
    }

    fn opens(&self, client: &mut Client, options: &Value) -> Result<BlockKey, String> {
        let open = OpenTab::of(opening_with(options));
        let open = Request::open_tab(self.session, None, &open);
        until("an answer of who makes pages", || {
            let operation = OperationId::from_bytes(rand_bytes());
            match client.apply(operation, &open) {
                Ok(applied) => Some(Ok(made(&applied))),
                Err(no) if format!("{no:?}").contains("creator_away") => None,
                Err(no) => Some(Err(format!("{no:?}"))),
            }
        })
    }

    /// What a person reads there when it did not start.
    fn why(client: &mut Client, page: BlockKey) -> String {
        client.until("it failed", |client| {
            state(client, page) == Some(RunState::Failed)
        });
        client.until("it says why", |client| note(client, page).is_some());
        note(client, page).unwrap()
    }
}

const PAGES: &str = "observe,create,input@page";

/// Neither does the owner: options are what others can write too.
#[test]
fn nobody_who_opens_a_page_says_what_is_run() {
    let host = Host::new(|home| set_browser(home, &["/no/such/browser"]));
    let ran = host.home.path().join("ran");
    let program = host.home.path().join("program");
    std::fs::write(&program, format!("#!/bin/sh\n: > '{}'\n", ran.display())).unwrap();
    let is_mine = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&program, is_mine).unwrap();
    let mut owner = Client::new(&host.home.path().join("two").join(SOCKET));
    owner.watch(host.session);
    let mut guest = host.guest("a guest with pages", &[PAGES]);
    for client in [&mut guest, &mut owner] {
        for options in [
            json!({"url": "http://a.invalid/", "browser": program}),
            json!({"url": "http://a.invalid/", "args": ["--renderer-cmd-prefix=/bin/sh"]}),
        ] {
            let page = host.opens(client, &options).unwrap();
            let why = Host::why(client, page);
            assert!(why.contains("[defaults] browser"), "{why}");
        }
        for url in ["file:///etc/hosts", "chrome://settings", "data:text/html,a"] {
            let page = host.opens(client, &json!({"url": url})).unwrap();
            let why = Host::why(client, page);
            assert!(why.contains("http and https addresses only"), "{why}");
        }
    }
    assert!(!ran.exists(), "somebody else's program ran");
}

/// Typing into a page reaches what this computer reaches.
#[test]
fn a_page_is_only_for_whom_it_is_named() {
    let host = Host::new(|home| set_browser(home, &["/no/such/browser"]));
    let all = format!("*@session:{}", host.session);
    let mut guest = host.guest("a guest of the session", &[&all]);
    let no = host.opens(&mut guest, &json!({"url": "http://a.invalid/"}));
    assert!(
        no.as_ref().is_err_and(|no| no.contains("not_allowed")),
        "{no:?}"
    );
}

/// What the profile of the browser says holds for what a page does as well.
#[test]
#[ignore = "needs a browser, named by CHROME"]
fn a_page_never_leaves_the_web() {
    let mut host = Host::new(set_chrome);
    let site = site();
    let mut guest = host.guest("a guest with pages", &[PAGES]);
    let page = host
        .opens(&mut guest, &json!({"url": format!("{site}frames")}))
        .unwrap();
    says(&mut guest, page, "ran web");
    for url in [
        "file:///etc/hosts",
        "FILE:///etc/hosts",
        "view-source:file:///etc/hosts",
        "chrome://version",
        "devtools://devtools/bundled/inspector.html",
        "data:text/html,a",
    ] {
        for client in [&mut guest, &mut host.owner] {
            let no = call(client, page, "navigate", &json!({"url": url}));
            assert!(
                format!("{no:?}").contains("http and https"),
                "{url}: {no:?}"
            );
        }
    }
    let away = json!({"url": format!("{site}away")});
    let no = call(&mut guest, page, "navigate", &away);
    assert!(format!("{no:?}").contains("ERR_UNSAFE_REDIRECT"), "{no:?}");

    let frames = json!({"url": format!("{site}frames")});
    call(&mut guest, page, "navigate", &frames).unwrap();
    says(&mut guest, page, "ran web");
    // A new window comes here.
    call(&mut guest, page, "click", &json!({"x": 20, "y": 20})).unwrap();
    says(&mut guest, page, "empty");

    let hosts = std::fs::read_to_string("/etc/hosts").unwrap_or_default();
    let line = hosts.lines().find(|line| line.len() > 8).unwrap_or("none");
    let tree = String::from_utf8(read(&mut guest, page, "tree")).unwrap();
    assert!(!tree.contains(line), "{tree}");
}
