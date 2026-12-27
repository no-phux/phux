//! `phux show`: what is no web address, as a tile.

use std::fs;

use super::*;
use crate::cli::Said;

/// It has a button, asks for something from elsewhere, and tries a socket and a
/// link. Its title says how far it got.
const REPORT: &str = "<!doctype html><title>report</title>\
    <button style='position:fixed;left:0;top:0;width:100px;height:100px' \
    onclick=\"document.title = 'pressed'\">Agree</button>\
    <script>const tried = [];\
    const says = what => { tried.push(what); document.title = tried.sort().join() };\
    fetch('SITEone', {mode: 'no-cors'}).then(() => says('got'), () => says('no fetch'));\
    const to = new WebSocket('SITE'.replace('http', 'ws')); to.onopen = () => says('open');\
    to.onerror = () => says('no socket');</script><a href='SITEtwo'>elsewhere</a>";

fn show(server: &Server, more: &[&str]) -> Said {
    let args = [&["show", "--json", "--session", "work"], more].concat();
    phux(server, &args)
}

fn tile(said: &Said) -> String {
    format!("@{}", said.json()["terminal_id"])
}

fn shown(server: &Server, tile: &str) -> String {
    let said = phux(server, &["snapshot", "--json", tile]);
    // It is away for a moment while its program comes back.
    if said.code != Some(0) {
        return said.err;
    }
    said.json()["text"].as_str().unwrap_or_default().to_owned()
}

fn tiles(server: &Server) -> usize {
    let all = phux(server, &["ls", "--json"]).json().to_string();
    all.matches("sh.phux.page").count()
}

/// It needs no browser, and stays when all that has it goes.
#[test]
fn a_document_is_shown_and_shown_anew_in_the_same_tile() {
    let mut server = Server::new();
    session(&mut Client::new(&server.socket()), "work");
    let plan = server.home.path().join("plan.md");
    let path = plan.to_str().unwrap().to_owned();
    fs::write(&plan, "# One").unwrap();
    let first = show(&server, &[&path]);
    let at = tile(&first);
    assert_eq!(first.json()["new"], true);
    until("the text", || {
        (shown(&server, &at) == "# One").then_some(())
    });

    fs::write(&plan, "# Two").unwrap();
    let again = show(&server, &[&path]);
    assert_eq!(
        (tile(&again), &again.json()["new"]),
        (at.clone(), &json!(false))
    );
    until("the new text", || {
        (shown(&server, &at) == "# Two").then_some(())
    });

    server.crash();
    until("it after a crash", || {
        (shown(&server, &at) == "# Two").then_some(())
    });
    phux(&server, &["upgrade", "--json"]).ok();
    until("it after an upgrade", || {
        (shown(&server, &at) == "# Two").then_some(())
    });
    assert!(server.end().success());
    server.again();
    phux(&server, &["relaunch", &at]).ok();
    until("it after a restart", || {
        (shown(&server, &at) == "# Two").then_some(())
    });
    assert!(server.end().success());
    server.again();
    // Whoever shows it again does not have to know that it ended.
    assert_eq!(tile(&show(&server, &[&path])), at);
    assert_ne!(tile(&show(&server, &[&path, "--new"])), at);
}

#[test]
fn what_cannot_be_shown_leaves_no_tile() {
    let server = Server::new();
    session(&mut Client::new(&server.socket()), "work");
    set_browser(server.home.path(), &no_browser());
    let file = |name: &str, bytes: &[u8]| {
        let path = server.home.path().join(name);
        fs::write(&path, bytes).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let large = file("large.md", &vec![b'a'; 4 * 1024 * 1024 + 1]);
    let unknown = file("unknown.bin", b"\0\xff");
    let broken = file("broken.md", b"\xff\xfe");
    let page = file("page.html", b"<p>one");
    for (args, why) in [
        (vec![&*large], "4 MiB"),
        (vec![&unknown], "nothing says what it is"),
        (vec![&broken], "UTF-8"),
        (vec!["/no/such.md"], "No such file"),
        (vec!["file:///etc/hosts"], "http and https"),
        (vec![&*page], "/no/such/browser"),
        (vec![&large, "--network"], "4 MiB"),
        (vec!["-", "--follow"], "--follow"),
    ] {
        let said = show(&server, &args);
        assert_ne!(said.code, Some(0), "{args:?}");
        let said = said.err;
        assert!(said.contains(why), "{args:?}: {said}");
    }
    until("no tile is left", || (tiles(&server) == 0).then_some(()));
}

/// The page is only what was given: nothing goes out, and a person is told.
#[test]
#[ignore = "needs a browser, named by CHROME"]
fn html_is_a_page_without_network() {
    let mut here = Here::new();
    let report = here.server.home.path().join("report.html");
    fs::write(&report, REPORT.replace("SITE", &here.site)).unwrap();
    let path = report.to_str().unwrap();
    let block = |here: &mut Here, more: &[&str]| {
        let args = [&[path], more].concat();
        let said = show(&here.server, &args);
        let alias = said.json()["terminal_id"].clone();
        here.join();
        let view = here.client.mirror.view().unwrap();
        let mut blocks = view.blocks();
        let block = blocks.find(|block| json!(block.alias.0) == alias);
        block.unwrap().key
    };
    let page = block(&mut here, &[]);
    says(&mut here.client, page, "no fetch,no socket");
    let site = here
        .site
        .trim_start_matches("http://")
        .trim_end_matches('/');
    let told = format!("shown without network; it asked for {site}");
    here.client.until("a person is told", |client| {
        note(client, page).as_deref() == Some(&told)
    });
    let no = call(
        &mut here.client,
        page,
        "navigate",
        &json!({"url": here.site}),
    );
    assert!(format!("{no:?}").contains("without network"), "{no:?}");

    // A link goes nowhere, and the page stays.
    let tree = String::from_utf8(read(&mut here.client, page, "tree")).unwrap();
    assert!(tree.contains("elsewhere"));
    phux(
        &here.server,
        &[
            "agent",
            "tree",
            "click",
            &at_of(&here, page),
            "--name",
            "elsewhere",
            "--role",
            "link",
        ],
    )
    .ok();
    call(&mut here.client, page, "click", &json!({"x": 20, "y": 20})).unwrap();
    says(&mut here.client, page, "pressed");
    call(&mut here.client, page, "reload", &json!({})).unwrap();
    says(&mut here.client, page, "no fetch,no socket");

    fs::write(&report, "<title>two</title>").unwrap();
    assert_eq!(block(&mut here, &[]), page);
    says(&mut here.client, page, "two");
    assert!(here.server.end().success());
    here.server.again();
    here.join();
    phux(&here.server, &["relaunch", &at_of(&here, page)]).ok();
    says(&mut here.client, page, "two");

    fs::write(&report, REPORT.replace("SITE", &here.site)).unwrap();
    let open = block(&mut here, &["--network"]);
    assert_ne!(open, page);
    here.client.until("it has the network", |client| {
        title(client, open).is_some_and(|title| title.contains("got"))
    });
}

fn at_of(here: &Here, block: BlockKey) -> String {
    let view = here.client.mirror.view().unwrap();
    format!("@{}", view.block(block).unwrap().alias.0)
}

/// It is drawn, and what it holds beside that does nothing.
#[test]
#[ignore = "needs a browser, named by CHROME"]
fn an_svg_is_a_picture_and_no_program() {
    let here = Here::new();
    let site = &here.site;
    let looks = |name: &str, what: &str| {
        let file = here.server.home.path().join(format!("{name}.svg"));
        let svg = format!(
            "<svg xmlns='http://www.w3.org/2000/svg' width='200' height='200'>{what}\
             <image href='{site}one' width='9' height='9'/><script>fetch('{site}two')</script></svg>"
        );
        fs::write(&file, svg).unwrap();
        let at = tile(&show(&here.server, &[file.to_str().unwrap()]));
        let shot = file.with_extension("png");
        let out = shot.to_str().unwrap();
        let args = ["agent", "surface", "snapshot", &at, "--out", out];
        // Also while it is loaded.
        phux(&here.server, &args).ok();
        until("it is loaded", || {
            let all = phux(&here.server, &["ls", "--json"]).json();
            let mut blocks = all["blocks"].as_array().unwrap().iter();
            let it = blocks.find(|block| block["at"] == json!(at)).unwrap();
            assert_eq!(it["note"], "shown without network");
            (it["activity"] == "idle").then_some(())
        });
        phux(&here.server, &args).ok();
        fs::read(shot).unwrap()
    };
    let nothing = looks("nothing", "");
    let red = "<rect width='200' height='200' fill='red'/>";
    assert_ne!(looks("red", red), nothing);
}
