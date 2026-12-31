//! Somebody who is not the owner opens pages and types into them.

use std::error::Error;
use std::net::SocketAddr;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use phux_client::blocks::opening;
use phux_core::block::{OnEnd, RunState};
use phux_dial::quic::{QuicDial, dial};
use phux_dial::{CertTrust, TlsClientIdentity};
use phux_protocol::v2::client::{Hello, Hold};
use phux_protocol::v2::host::open::WRITE;
use tokio::io::{AsyncWriteExt as _, copy};

use super::*;
use crate::life::sh;
use crate::line::Computer;
use crate::paired;
use crate::phone::doors;
use crate::server::in_this_thread;

pub type Tested<T = ()> = Result<T, Box<dyn Error>>;

/// It says which of its frames ran. One is nowhere on the web.
pub const FRAMES: &str = "<!doctype html><title>frames</title><script>\
    let ran = []; onmessage = e => { ran.push(e.data); document.title = 'ran ' + ran.sort() }</script>\
    <iframe src=\"data:text/html,<script>parent.postMessage('data', '*')</script>\"></iframe>\
    <iframe src='/inner'></iframe>\
    <button style='position:fixed;left:0;top:0;width:100px;height:100px' \
    onclick=\"window.open('/window')\">new</button>";
/// Its other frame, which takes its time.
pub const INNER: &str = "<script>setTimeout(() => parent.postMessage('web', '*'), 500)</script>";

/// A server that devices are paired with, and one who makes pages beside it.
pub struct Host {
    _pages: Pages,
    pub here: Computer,
    server: Child,
    quic: SocketAddr,
    token: Vec<u8>,
    pub owner: Client,
    pub session: SessionKey,
}

impl Drop for Host {
    fn drop(&mut self) {
        let stopped = self.here.stops();
        let _ = self.server.wait();
        assert!(stopped.is_ok() || std::thread::panicking());
    }
}

impl Host {
    pub fn new(browser: &[String]) -> Tested<Self> {
        let here = Computer::new()?;
        let browser = json!(browser);
        let config = format!(
            "[defaults]\nshell = \"/bin/sh\"\nbrowser = {browser}\n[policy]\nmode = \"paired\"\n\
             [audit]\nreads = \"full\"\n"
        );
        configure(here.home.path(), &config)?;
        here.does(&["workload", "authority", "--init"])?;
        let quic = doors().ok_or("no free ports")?.0;
        let mut command = here.command(&["server", "--no-seed", "--quic", &quic.to_string()]);
        command.env("PHUX_LOG", here.home.path().join("log"));
        command.env("RUST_LOG", "phux=trace");
        // As on an address that others reach: here a token would not be asked for.
        let server = command.env("PHUX_WS_SECURE", "1").spawn()?;
        let pair = until("a door to pair with", || {
            let said = here.phux(&["pair", "--json"]).ok()?;
            (said.code == Some(0)).then(|| said.json())
        });
        let token = pair["token"].as_str().ok_or("no token")?;
        let token = phux_dial::quic::parse_token_hex(token)?;
        let mut owner = Client::new(&here.socket());
        let session = session(&mut owner, "work");
        let pages = Pages(here.command(&["creator", "page"]).spawn()?);
        Ok(Self {
            _pages: pages,
            here,
            server,
            quic,
            token,
            owner,
            session,
        })
    }

    /// Where its server writes down all that it does.
    pub fn log(&self) -> PathBuf {
        self.here.home.path().join("log")
    }

    /// One that failed, as there is no browser.
    pub fn failed(&self, options: &Value) -> Tested<BlockKey> {
        let mut owner = Client::new(&self.here.socket());
        owner.watch(self.session);
        let mut page = opening_with(options);
        page.block.on_end = OnEnd::Keep;
        let page = self.opens_as(&mut owner, page)?;
        Self::why(&mut owner, page);
        Ok(page)
    }

    /// A device that is paired to do that, and is in over the network.
    pub fn device(&self, name: &str, scopes: &[&str]) -> Client {
        let enrolled = paired::enroll(self.here.home.path(), name, scopes, |args, stdin| {
            paired::output_with_stdin(self.here.command(args), stdin)
        });
        let mut device = Client::over(carried(QuicDial {
            addr: self.quic,
            alternates: Vec::new(),
            server_name: "localhost".to_owned(),
            token: Some(self.token.clone()),
            trust: CertTrust::SkipVerify,
            inner: None,
            identity: Some(TlsClientIdentity::PemFiles {
                certificate: enrolled.cert,
                private_key: enrolled.key,
            }),
        }));
        device.greet(Hello::new(name));
        device.watch(self.session);
        device
    }

    /// One who may arrange the session, and what else `more` says.
    pub fn guest(&self, name: &str, more: &str) -> Client {
        let verbs = "inventory,observe,create,bind,organize";
        self.device(name, &[&format!("{verbs}@session:{}", self.session), more])
    }

    fn opens(&self, client: &mut Client, options: &Value) -> Result<BlockKey, String> {
        self.opens_as(client, opening_with(options))
    }

    pub fn opens_as(&self, client: &mut Client, what: Opening) -> Result<BlockKey, String> {
        let open = OpenTab::of(what);
        let open = Request::open_tab(self.session, None, &open);
        until("an answer of who makes it", || {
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

/// The other end of a connection over the network, for as long as it is held.
fn carried(to: QuicDial) -> UnixStream {
    let (here, there) = UnixStream::pair().unwrap();
    there.set_nonblocking(true).unwrap();
    std::thread::spawn(move || {
        in_this_thread(async {
            let there = tokio::net::UnixStream::from_std(there).unwrap();
            let (_endpoint, _connection, mut send, mut recv) = dial(&to).await.unwrap();
            let (mut reads, mut writes) = there.into_split();
            let out = async {
                let _ = copy(&mut reads, &mut send).await;
                let _ = send.finish();
            };
            let back = async {
                let _ = copy(&mut recv, &mut writes).await;
                let _ = writes.shutdown().await;
            };
            tokio::join!(out, back);
        });
    });
    here
}

const PAGES: &str = "observe,create,input@page";

pub fn is_refused<T: std::fmt::Debug, No: std::fmt::Debug>(what: &str, answer: &Result<T, No>) {
    let no = answer.as_ref().err().map(|no| format!("{no:?}"));
    assert!(
        no.is_some_and(|no| no.contains("not_allowed")),
        "{what}: {answer:?}"
    );
}

/// Whatever can be done in a page, by name and by hand.
fn does_all(client: &mut Client, page: BlockKey) -> Vec<(&'static str, Result<Value, Failed>)> {
    let mut did = Vec::new();
    for (method, args) in [
        ("navigate", json!({"url": "http://a.invalid/"})),
        ("click", json!({"x": 20, "y": 20})),
        ("type", json!({"text": "from afar"})),
        ("paste", json!({"text": "from afar"})),
        ("key", json!({"key": "x"})),
        ("scroll", json!({"dx": 0, "dy": 50})),
        ("back", json!({})),
        ("forward", json!({})),
        ("reload", json!({})),
        ("drag", json!({"x1": 20, "y1": 20, "x2": 60, "y2": 20})),
    ] {
        did.push((method, call(client, page, method, &args)));
    }
    let took = client.lease(page, Hold::Take, None);
    did.push(("take the keyboard", took.map(|_| Value::Null)));
    did
}

fn acts_by_hand(client: &mut Client, view: StreamId) {
    for action in [MouseAction::Press, MouseAction::Release] {
        pointer(client, view, action, MouseButton::Left);
    }
    let one = PhysicalKey::Digit1;
    key(client, view, one, ModSet::empty(), Some("1"));
}

/// Each device has a record, and what it says is all that the device can do.
#[test]
#[ignore = "needs a browser, named by CHROME"]
fn a_device_does_in_a_page_what_its_record_says() -> Tested {
    let mut host = Host::new(&chrome())?;
    let url = json!({"url": site()});
    let [ours, theirs] = [(); 2].map(|()| {
        let open = Request::open_tab(host.session, None, &OpenTab::of(opening_with(&url)));
        until("a page", || {
            let operation = OperationId::from_bytes(rand_bytes());
            let made_it = host.owner.apply(operation, &open);
            made_it.ok().map(|applied| made(&applied))
        })
    });
    for page in [ours, theirs] {
        says(&mut host.owner, page, "empty");
    }
    let looks = format!("inventory,observe@session:{}", host.session);
    let may_type = format!("input@resource:{ours}");

    let mut looker = host.device("looks", &[&looks, "observe@page"]);
    let view = look(&mut looker, ours, "image/jpeg", pixels(600, 400, 100));
    assert!(measure(&picture(&mut looker, view)).is_some());
    acts_by_hand(&mut looker, view);
    for (what, answer) in does_all(&mut looker, ours) {
        is_refused(what, &answer);
    }
    is_refused("open a page", &host.opens(&mut looker, &url));
    let runs = Request::open_tab(host.session, None, &OpenTab::of(sh()));
    let ran = looker.apply(OperationId::from_bytes(rand_bytes()), &runs);
    is_refused("run a program", &ran);

    let mut typer = host.device("types", &[&looks, "observe@page", &may_type]);
    let view = look(&mut typer, theirs, "image/jpeg", pixels(600, 400, 100));
    acts_by_hand(&mut typer, view);
    for (what, answer) in does_all(&mut typer, theirs) {
        is_refused(what, &answer);
    }
    is_refused("open a page", &host.opens(&mut typer, &url));
    call(&mut typer, ours, "click", &json!({"x": 20, "y": 20})).unwrap();
    call(&mut typer, ours, "type", &json!({"text": "mine"})).unwrap();
    says(&mut typer, ours, "mine at 0");
    // Anything that the devices did before would be here by now.
    call(&mut host.owner, theirs, "click", &json!({"x": 20, "y": 20})).unwrap();
    for page in [ours, theirs] {
        call(&mut host.owner, page, "type", &json!({"text": "!"})).unwrap();
    }
    says(&mut host.owner, ours, "mine! at 0");
    says(&mut host.owner, theirs, "! at 0");
    Ok(())
}

/// Neither does the owner: options are what others can write too.
#[test]
fn nobody_who_opens_a_page_says_what_is_run() -> Tested {
    let host = Host::new(&no_browser())?;
    let ran = host.here.home.path().join("ran");
    let program = host.here.home.path().join("program");
    std::fs::write(&program, format!("#!/bin/sh\n: > '{}'\n", ran.display())).unwrap();
    let is_mine = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&program, is_mine).unwrap();
    let mut owner = Client::new(&host.here.socket());
    owner.watch(host.session);
    let mut guest = host.guest("pages", PAGES);
    for client in [&mut guest, &mut owner] {
        for options in [
            json!({"url": "http://a.invalid/", "browser": program}),
            json!({"url": "http://a.invalid/", "args": ["--renderer-cmd-prefix=/bin/sh"]}),
        ] {
            let page = host.opens(client, &options).unwrap();
            let why = Host::why(client, page);
            assert!(why.contains("the settings of the browser plugin"), "{why}");
        }
        for url in ["file:///etc/hosts", "chrome://settings", "data:text/html,a"] {
            let page = host.opens(client, &json!({"url": url})).unwrap();
            let why = Host::why(client, page);
            assert!(why.contains("http and https addresses only"), "{why}");
        }
    }
    assert!(!ran.exists(), "somebody else's program ran");
    Ok(())
}

/// Typing into a page reaches what this computer reaches.
#[test]
fn a_page_is_only_for_whom_it_is_named() -> Tested {
    let host = Host::new(&no_browser())?;
    let all = format!("*@session:{}", host.session);
    let mut guest = host.guest("session", &all);
    let no = host.opens(&mut guest, &json!({"url": "http://a.invalid/"}));
    is_refused("open a page", &no);
    Ok(())
}

/// What the profile of the browser says holds for what a page does as well.
#[test]
#[ignore = "needs a browser, named by CHROME"]
fn a_page_never_leaves_the_web() -> Tested {
    let mut host = Host::new(&chrome())?;
    let site = site();
    let mut guest = host.guest("pages", PAGES);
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
    Ok(())
}

/// A document reaches nothing, so it is not only for whom `page` is named. HTML
/// is a page.
#[test]
fn a_document_is_for_whoever_may_open_and_type() -> Tested {
    let mut host = Host::new(&no_browser())?;
    let on = format!("@session:{}", host.session);
    let document = opening(
        phux_document::CREATOR,
        phux_document::FLAVOR,
        &json!({"name": "plan"}),
    )?;
    let open = Request::open_tab(host.session, None, &OpenTab::of(document));
    let write = |client: &mut Client, block, format: &str, text: &str| {
        let block = at(client, block);
        client.ask(|request_id| {
            let write = BlockCall {
                request_id,
                caller: None,
                to: Box::new(Target::Block(block)),
                method: WRITE.to_owned(),
                args: wire::Opaque::new(format, text.as_bytes().to_vec()),
                operation: same(&OperationId::from_bytes(rand_bytes())),
                confirm: None,
                within_ms: None,
                asked_by: None,
            };
            write.into()
        })
    };
    let made_it = until("a document", || {
        let operation = OperationId::from_bytes(rand_bytes());
        let applied = host.owner.apply(operation, &open);
        applied.ok().map(|applied| made(&applied))
    });
    host.owner.until("it is there", |client| {
        state(client, made_it) == Some(RunState::Running)
    });
    let mut looker = host.device("looks", &[&format!("inventory,observe{on}")]);
    is_refused("write", &write(&mut looker, made_it, "text/plain", "a"));

    let mut guest = host.guest("writes", &format!("input{on}"));
    write(&mut guest, made_it, "text/markdown", "# a").map_err(|no| format!("{no:?}"))?;
    let no = write(&mut guest, made_it, "text/html", "<p>a");
    assert!(format!("{no:?}").contains("cannot show"), "{no:?}");
    guest
        .apply(OperationId::from_bytes(rand_bytes()), &open)
        .map_err(|no| format!("{no:?}"))?;
    is_refused("open HTML", &host.opens(&mut guest, &json!({"shown": "a"})));
    Ok(())
}
