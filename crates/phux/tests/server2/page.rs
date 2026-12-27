//! A page of a real browser: `phux creator page` beside a server.
//!
//! `CHROME` names the browser, and `CHROME_ARGS` what else it needs here, such
//! as `--no-sandbox` where the system forbids browsers their own. The settings of
//! the server's owner say both.

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_core::block::{BlockKey, FlavorRef, Opaque, RunState};
use phux_core::{OperationId, SessionKey};
use phux_protocol::ids::StreamId;
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};
use phux_protocol::input::mouse::{MouseAction, MouseButton, MouseEvent};
use phux_protocol::v2::client::{
    BlockCall, BlockRead, Resize, Target, ViewClose, ViewOpen, ViewShown,
};
use phux_protocol::v2::server::{Failed, ToClient};
use phux_protocol::v2::{self as wire};
use serde_json::{Value, json};

use crate::cli::{phux, with};
use crate::client::{Client, rand_bytes, same};
use crate::life::{made, session, state};
use crate::person::configure;
use crate::server::{Server, built, until};

pub mod ends;
mod film;
pub mod guest;
pub mod moves;
mod show;

/// A field over the whole width, on a page that is 5000 points high. Its title
/// says what was typed and how far it was scrolled.
const FORM: &str = "<!doctype html><title>empty</title><body style='margin:0;height:5000px'>\
    <input id=i style='position:fixed;left:0;top:0;width:100%;height:100px'>\
    <script>const say = () => document.title = i.value + ' at ' + Math.round(scrollY);\
    i.oninput = say; onscroll = say</script>";

/// Serves the form at every address but one, until the test is over.
pub fn site() -> String {
    let listens = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listens.local_addr().unwrap();
    std::thread::spawn(move || {
        // A browser opens some that it asks nothing on.
        for stream in listens.incoming() {
            let stream = stream.unwrap();
            std::thread::spawn(move || answer(stream));
        }
    });
    format!("http://{at}/")
}

fn answer(mut stream: std::net::TcpStream) {
    let mut asked = [0; 4096];
    let _ = stream.read(&mut asked);
    let is_for = |path: &str| asked.starts_with(format!("GET /{path}").as_bytes());
    let page = match () {
        () if is_for("moves") => moves::PAGE,
        () if is_for("long") => ends::LONG,
        () if is_for("frames") => guest::FRAMES,
        () if is_for("inner") => guest::INNER,
        () if is_for("bare") => "<!doctype html><p>nothing",
        () if is_for("asks") => {
            "<!doctype html><script>document.title = 'asked ' + location.search</script>"
        }
        () => FORM,
    };
    let length = page.len();
    let status = if is_for("away") {
        "302 Found\r\nLocation: file:///etc/hosts"
    } else {
        "200 OK"
    };
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: text/html\r\nConnection: close");
    let _ = write!(stream, "{head}\r\nContent-Length: {length}\r\n\r\n{page}");
}

/// The program that has the pages.
struct Pages(Child);

/// Have the owner's settings say that pages are shown by `browser`.
fn set_browser(home: &Path, browser: &[String]) {
    configure(home, &shown_by(browser)).unwrap();
}

fn shown_by(browser: &[String]) -> String {
    format!("[defaults]\nbrowser = {}\n", json!(browser))
}

pub fn shown_by_chrome() -> String {
    shown_by(&chrome())
}

/// The browser that this was started for.
pub fn chrome() -> Vec<String> {
    let chrome = std::env::var("CHROME").unwrap_or_else(|_| "chrome".to_owned());
    let args = std::env::var("CHROME_ARGS").unwrap_or_default();
    let args = args.split_whitespace().map(str::to_owned);
    std::iter::once(chrome).chain(args).collect()
}

pub fn set_chrome(home: &Path) {
    set_browser(home, &chrome());
}

/// One that is nowhere.
pub fn no_browser() -> Vec<String> {
    vec!["/no/such/browser".to_owned()]
}

impl Pages {
    fn new(home: &Path, socket: &Path) -> Self {
        let mut command = Command::new(built("phux"));
        command
            .env_clear()
            .env("HOME", home)
            .env("PATH", "/usr/bin:/bin:/run/current-system/sw/bin")
            .arg("--socket")
            .arg(socket)
            .args(["creator", "page"])
            .stdin(Stdio::null());
        Self(command.spawn().unwrap())
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        // Its browsers end with it.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub fn opening(url: &str) -> Opening {
    opening_with(&json!({"url": url}))
}

fn opening_with(options: &Value) -> Opening {
    let flavor = FlavorRef {
        creator: phux_page::CREATOR.parse().unwrap(),
        flavor: phux_page::FLAVOR.parse().unwrap(),
        from: None,
        base: None,
    };
    let options = Opaque {
        format: phux_page::FORMAT.into(),
        bytes: options.to_string().into_bytes().into(),
    };
    Opening::new(flavor, options)
}

pub fn at(client: &Client, block: BlockKey) -> wire::BlockRef {
    wire::BlockRef {
        host: same(&client.host),
        block: same(&block),
    }
}

/// A size, and how dense the display is.
pub const fn pixels(width: u32, height: u32, scale: u16) -> (wire::Size, Option<u16>) {
    let size = wire::Size {
        width,
        height,
        unit: wire::Open::Known(wire::SizeUnit::Pixels),
        cell: None,
    };
    (size, Some(scale))
}

pub fn look(
    client: &mut Client,
    block: BlockKey,
    format: &str,
    (size, scale): (wire::Size, Option<u16>),
) -> StreamId {
    let block = at(client, block);
    let opened = client.ask(|request_id| {
        let open = ViewOpen {
            request_id,
            caller: None,
            block,
            output: String::new(),
            formats: vec![format.to_owned()],
            size: Some(size),
            after_log: None,
            after_run: None,
            after: None,
            only_looks: None,
            up: None,
            answers: Some(true),
            scale,
            gives_way: None,
            asked_by: None,
        };
        open.into()
    });
    let Ok(ToClient::ViewOpened(opened)) = opened else {
        panic!("that is no answer: {opened:?}");
    };
    opened.stream
}

/// Wait for the next picture, and say that it was shown.
pub fn picture(client: &mut Client, stream: StreamId) -> Vec<u8> {
    client.until("a picture", |client| {
        client.newest.iter().any(|newest| newest.stream == stream)
    });
    let at = client
        .newest
        .iter()
        .position(|newest| newest.stream == stream);
    let newest = client.newest.remove(at.unwrap()).unwrap();
    let cut = client.views[&stream].cuts;
    client.send(ViewShown { stream, cut });
    newest.body
}

/// Pictures until one has this size.
pub fn picture_of(client: &mut Client, stream: StreamId, size: (u32, u32)) {
    until("a picture of that size", || {
        (measure(&picture(client, stream)) == Some(size)).then_some(())
    });
}

/// How large a PNG or a JPEG is.
fn measure(picture: &[u8]) -> Option<(u32, u32)> {
    if picture.starts_with(b"\x89PNG") {
        let side = |at: usize| {
            Some(u32::from_be_bytes(
                picture.get(at..at + 4)?.try_into().ok()?,
            ))
        };
        return Some((side(16)?, side(20)?));
    }
    let mut at = 2;
    loop {
        let part = picture.get(at..at + 9)?;
        let two = |at: usize| u32::from(part[at]) << 8 | u32::from(part[at + 1]);
        if matches!(part[1], 0xC0..=0xC2) {
            return Some((two(7), two(5)));
        }
        at += 2 + two(2) as usize;
    }
}

#[track_caller]
pub fn call(
    client: &mut Client,
    block: BlockKey,
    method: &str,
    args: &Value,
) -> Result<Value, Failed> {
    let block = at(client, block);
    let answer = client.ask(|request_id| {
        let call = BlockCall {
            request_id,
            caller: None,
            to: Box::new(Target::Block(block)),
            method: method.to_owned(),
            args: wire::Opaque::new(phux_page::FORMAT, args.to_string().into_bytes()),
            operation: same(&OperationId::from_bytes(rand_bytes())),
            confirm: None,
            within_ms: None,
            asked_by: None,
        };
        call.into()
    })?;
    let ToClient::BlockResult(answer) = answer else {
        panic!("that is no answer: {answer:?}");
    };
    Ok(serde_json::from_slice(&answer.result.bytes).unwrap())
}

pub fn read(client: &mut Client, block: BlockKey, method: &str) -> Vec<u8> {
    let answer = reads(client, block, method);
    answer.unwrap_or_else(|why| panic!("that is no answer: {why}"))
}

pub fn reads(client: &mut Client, block: BlockKey, method: &str) -> Result<Vec<u8>, String> {
    let block = at(client, block);
    let answer = client.ask(|request_id| {
        let read = BlockRead {
            request_id,
            caller: None,
            to: Box::new(Target::Block(block)),
            method: method.to_owned(),
            args: wire::Opaque::new(phux_page::FORMAT, b"{}".to_vec()),
            asked_by: None,
        };
        read.into()
    });
    match answer {
        Ok(ToClient::BlockResult(answer)) => Ok(answer.result.bytes.to_vec()),
        other => Err(format!("{other:?}")),
    }
}

pub fn title(client: &Client, block: BlockKey) -> Option<String> {
    let view = client.mirror.view()?;
    view.live_of(block)?.status.as_ref()?.title.clone()
}

fn note(client: &Client, block: BlockKey) -> Option<String> {
    let view = client.mirror.view()?;
    view.live_of(block)?.status.as_ref()?.note.clone()
}

#[track_caller]
pub fn says(client: &mut Client, block: BlockKey, what: &str) {
    client.until(what, |client| title(client, block).as_deref() == Some(what));
}

pub fn key(
    client: &mut Client,
    stream: StreamId,
    key: PhysicalKey,
    mods: ModSet,
    text: Option<&str>,
) {
    for action in [KeyAction::Press, KeyAction::Release] {
        let event = KeyEvent {
            action,
            key,
            mods,
            consumed_mods: ModSet::empty(),
            composing: false,
            text: text.map(str::to_owned),
            unshifted_codepoint: None,
        };
        client.event_in(stream, &InputEvent::Key(event));
    }
}

pub fn pointer(client: &mut Client, stream: StreamId, action: MouseAction, button: MouseButton) {
    let event = MouseEvent {
        action,
        button,
        mods: ModSet::empty(),
        x: 300.0,
        y: 100.0,
    };
    client.event_in(stream, &InputEvent::Mouse(event));
}

struct Here {
    server: Server,
    client: Client,
    session: SessionKey,
    site: String,
}

impl Here {
    fn new() -> Self {
        let server = Server::new();
        let mut client = Client::new(&server.socket());
        let session = session(&mut client, "work");
        set_chrome(server.home.path());
        Self {
            server,
            client,
            session,
            site: site(),
        }
    }

    /// A person who comes back to the server that is there now.
    fn join(&mut self) {
        self.client = Client::new(&self.server.socket());
        self.client.watch(self.session);
    }

    fn open(&mut self, path: &str) -> BlockKey {
        let open = OpenTab::of(opening(&format!("{}{path}", self.site)));
        let open = Request::open_tab(self.session, None, &open);
        made(&self.client.done(&open))
    }
}

/// Typed into, scrolled, hidden, asked while hidden, and still there when the
/// server was killed and when a new program took its place.
#[test]
#[ignore = "needs a browser, named by CHROME"]
fn a_page_is_a_tile_like_any_other() {
    let mut here = Here::new();
    let page = here.open("one");
    let client = &mut here.client;
    says(client, page, "empty");
    let view = look(client, page, "image/jpeg", pixels(1200, 800, 200));
    picture_of(client, view, (1200, 800));

    // The field is 100 points high, so 200 pixels.
    pointer(client, view, MouseAction::Press, MouseButton::Left);
    pointer(client, view, MouseAction::Release, MouseButton::Left);
    key(client, view, PhysicalKey::H, ModSet::empty(), Some("h"));
    key(client, view, PhysicalKey::I, ModSet::empty(), Some("i"));
    says(client, page, "hi at 0");
    key(client, view, PhysicalKey::Backspace, ModSet::empty(), None);
    says(client, page, "h at 0");
    pointer(client, view, MouseAction::Press, MouseButton::Five);
    says(client, page, "h at 100");
    let (size, scale) = pixels(600, 400, 100);
    client.send(Resize {
        stream: view,
        size,
        scale,
    });
    picture_of(client, view, (600, 400));

    // One that can draw nothing else gets the same page as a PNG.
    let sharp = look(client, page, "image/png", pixels(600, 400, 100));
    assert!(picture(client, sharp).starts_with(b"\x89PNG"));
    for stream in [view, sharp] {
        client.send(ViewClose { stream });
    }
    call(client, page, "type", &json!({"text": "ello"})).unwrap();
    call(client, page, "scroll", &json!({"dx": 0, "dy": 50})).unwrap();
    says(client, page, "hello at 150");
    assert_eq!(measure(&read(client, page, "look")), Some((600, 400)));
    let tree = String::from_utf8(read(client, page, "tree")).unwrap();
    assert!(tree.contains("hello") && tree.contains("backendDOMNodeId"));

    here.server.crash();
    here.join();
    let client = &mut here.client;
    says(client, page, "hello at 150");
    let view = look(client, page, "image/jpeg", pixels(600, 400, 100));
    picture_of(client, view, (600, 400));
    key(
        client,
        view,
        PhysicalKey::Digit1,
        ModSet::empty(),
        Some("1"),
    );
    says(client, page, "hello1 at 150");

    let said = phux(&here.server, &["upgrade", "--json"]);
    assert_eq!(said.code, Some(0), "{said:?}");
    here.join();
    let client = &mut here.client;
    says(client, page, "hello1 at 150");
    let view = look(client, page, "image/jpeg", pixels(600, 400, 100));
    picture_of(client, view, (600, 400));
    let one = PhysicalKey::Digit1;
    key(client, view, one, ModSet::empty(), Some("1"));
    says(client, page, "hello11 at 150");
}

/// By name, as a script or an agent does it.
#[test]
#[ignore = "needs a browser, named by CHROME"]
fn a_page_goes_where_it_is_told() {
    let mut here = Here::new();
    let page = here.open("one");
    let other = format!("{}two", here.site);
    let client = &mut here.client;
    says(client, page, "empty");
    let none = json!({});
    assert!(
        call(client, page, "back", &none).is_err(),
        "it was nowhere else"
    );
    let is_at = |client: &mut Client, end: &str| {
        client.until(end, |client| {
            let live = client.mirror.view().and_then(|view| view.live_of(page));
            let status = live.and_then(|live| live.status.as_ref());
            status.is_some_and(|status| status.note.as_ref().is_some_and(|url| url.ends_with(end)))
        });
    };
    call(client, page, "navigate", &json!({"url": other})).unwrap();
    is_at(client, "/two");
    call(client, page, "back", &none).unwrap();
    is_at(client, "/one");
    call(client, page, "forward", &none).unwrap();
    is_at(client, "/two");
    call(client, page, "click", &json!({"x": 20, "y": 20})).unwrap();
    call(client, page, "key", &json!({"key": "x"})).unwrap();
    says(client, page, "x at 0");
    call(client, page, "key", &json!({"key": "Control+a"})).unwrap();
    let marked = read(client, page, "copy");
    assert_eq!(marked, br#"{"text":"x"}"#);
    let no = call(
        client,
        page,
        "navigate",
        &json!({"url": "http://127.0.0.1:1/"}),
    );
    assert!(format!("{no:?}").contains("ERR_"), "{no:?}");
    let wrong = call(client, page, "key", &json!({"key": "Nothing"}));
    assert!(
        format!("{wrong:?}").contains("there is no key"),
        "{wrong:?}"
    );
}

/// A browser that is not there is a tile that says so.
#[test]
fn a_page_without_a_browser_says_why() {
    let mut here = Here::new();
    set_browser(here.server.home.path(), &no_browser());
    let page = here.open("one");
    here.client.until("it failed", |client| {
        state(client, page) == Some(RunState::Failed)
    });
    let why = |client: &mut Client| {
        client.until("it says why", |client| note(client, page).is_some());
        note(client, page)
    };
    let said = why(&mut here.client);
    assert!(
        said.as_deref().unwrap().contains("/no/such/browser"),
        "{said:?}"
    );
    // Whoever comes back after a restart reads the same.
    here.server.restart();
    here.join();
    assert_eq!(why(&mut here.client), said);
}

/// The words are those of a 1.x server. Nobody started what makes pages.
#[test]
#[ignore = "needs a browser, named by CHROME"]
fn the_command_line_has_pages_by_the_same_words() {
    let server = Server::new();
    let shell = with(&server, "work", &["cat"]);
    let site = site();
    let one = format!("{site}one");
    let spawn = |browser: &str, more: &[&str]| {
        let page = ["spawn", "--json", "--target", &shell, "--app", browser];
        phux(&server, &[&page[..], &["--browser", &one], more].concat())
    };
    set_chrome(server.home.path());
    for no in [
        spawn("/bin/sh", &[]),
        spawn("chrome", &["--", "--no-sandbox"]),
    ] {
        assert_eq!(no.code, Some(2), "{no:?}");
        assert!(no.err.contains("[defaults] browser"), "{no:?}");
    }
    let page = spawn("chromium", &[]).json();
    let page = format!("@{}", page["terminal_id"]);
    let tree = |what: &str| {
        until(what, || {
            let tree = phux(&server, &["agent", "tree", "snapshot", &page, "--json"]).json();
            tree["document"].to_string().contains(what).then_some(())
        });
    };
    let page_does = |args: &[&str]| {
        let args = [&["agent", "page"], args, &["--json"]].concat();
        assert_eq!(phux(&server, &args).json()["sent"], page.as_str());
    };
    let follow = [
        "agent",
        "tree",
        "follow",
        &page,
        "--until",
        "textbox",
        "--timeout",
        "30",
    ];
    assert_eq!(phux(&server, &follow).code, Some(0));
    let never = [
        "agent",
        "tree",
        "follow",
        &page,
        "--until",
        "no such words",
        "--timeout",
        "1",
    ];
    assert_eq!(phux(&server, &never).code, Some(124));
    let other = spawn("chromium", &[]).json();
    let other = format!("@{}", other["terminal_id"]);
    let waits = [
        "agent",
        "tree",
        "follow",
        &other,
        "--until",
        "nowhere",
        "--json",
        "--timeout",
        "60",
    ];
    let over = std::thread::scope(|scope| {
        let over = scope.spawn(|| phux(&server, &waits));
        until("the page", || {
            let tree = phux(&server, &["agent", "tree", "snapshot", &other, "--json"]).json();
            tree["document"]
                .to_string()
                .contains("textbox")
                .then_some(())
        });
        assert_eq!(phux(&server, &["kill", "--yes", &other]).code, Some(0));
        over.join().unwrap()
    });
    assert!(over.err.contains("the tree closed"), "{over:?}");
    assert!(over.err.contains("\"cause_code\":\"closed\""), "{over:?}");
    page_does(&["click", &page, "20", "20"]);
    page_does(&["type", &page, "by hand"]);
    tree("by hand at 0");
    page_does(&["scroll", &page, "0", "70"]);
    tree("by hand at 70");

    page_does(&["key", &page, "Backspace"]);
    tree("by han at 70");
    let shot = server.home.path().join("shot.png");
    let out = shot.to_str().unwrap();
    phux(
        &server,
        &["agent", "surface", "snapshot", &page, "--out", out],
    );
    assert!(std::fs::read(&shot).unwrap().starts_with(b"\x89PNG"));
    let no = phux(&server, &["agent", "page", "type", &shell, "x", "--json"]);
    assert_ne!(no.code, Some(0), "a shell is no page");
}
