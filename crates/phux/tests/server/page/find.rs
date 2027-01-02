//! Looking for text in all of a page, and in all pages.

use std::time::{Duration, Instant};

use super::*;
use crate::life::with_sh;

/// It has the word in a row of elements, in a form whose fields are called as
/// what a script needs, in a shadow, far below, and in two frames, one of which
/// is of another site. What is not drawn has it too. Its title says how often
/// something changed it, and where it is.
pub(super) const PAGE: &str = "<!doctype html><title>new</title><body>\
    <p>The quick <b>need</b><i>le</i>\n\n  and more</p>\
    <p hidden>a hidden needle</p><textarea>a typed needle</textarea>\
    <form><input name=nodeType><input name=parentNode><input name=shadowRoot>a needle in a form</form>\
    <x-a></x-a><p>nee</p><p>dle</p>\
    <p id=low style='margin-top:4000px'>Needle far below</p>\
    <iframe src=/framed></iframe><iframe id=other></iframe><script>\
    customElements.define('x-a', class extends HTMLElement { constructor() { super();\
    this.attachShadow({mode: 'open'}).innerHTML = '<p>a needle in a shadow</p>' } });\
    let changes = 0; const say = () =>\
    document.title = changes + (scrollY > 2000 ? ' low' : scrollY > 0 ? ' between' : ' top');\
    onscroll = say; onload = () => { new MutationObserver(all => { changes += all.length; say() })\
    .observe(document.body, {subtree: true, childList: true, attributes: true, characterData: true});\
    say() }; other.src = `http://localhost:${location.port}/framed`</script>";

/// More than anybody goes through.
pub(super) const LARGE: &str = "<!doctype html><title>large</title><body><script>\
    document.body.innerHTML = '<p>one <b>nee</b>dle of many</p>'.repeat(30000)</script>";

/// White, with a word at its top and clouds beside the word far below. A click
/// there says where it was.
pub(super) const DEEP: &str = "<!doctype html><title>deep</title><body style='margin:0;height:9000px'>\
    <p style='position:absolute;top:0;margin:0'>above</p>\
    <canvas id=c width=400 height=300 style='position:absolute;left:0;top:6000px'></canvas>\
    <p style='position:absolute;top:6100px;background:white'>a needle</p><script>\
    const on = c.getContext('2d'), all = on.createImageData(400, 300);\
    for (let n = 0; n < all.data.length; n++) all.data[n] = n % 4 == 3 ? 255 : Math.random() * 256;\
    on.putImageData(all, 0, 0);\
    onclick = e => document.title = e.clientX + ' ' + e.clientY</script>";

fn found(at: u64, of: u64, more: bool) -> Value {
    json!({"at": at, "of": of, "more": more})
}

#[track_caller]
fn find(client: &mut Client, page: BlockKey, text: &str, step: i8) -> Value {
    let asked = json!({"text": text, "exact": false, "step": step});
    call(client, page, "find", &asked).unwrap()
}

#[test]
#[ignore = "needs a browser, named by CHROME"]
fn a_page_is_looked_through_whole() {
    let mut here = Here::new();
    let page = here.open("find");
    // The same page, in which nobody looks for anything.
    let other = here.open("find");
    let client = &mut here.client;
    says(client, page, "0 top");
    says(client, other, "0 top");
    until("the frame of another site", || {
        (find(client, page, "framed", 0)["of"] == 2).then_some(())
    });
    // The title comes after the answer, and would still say where it was. The
    // scroll below is answered before the page knows of it, too.
    says(client, page, "0 low");
    find(client, page, "", 0);
    let to_top = json!({"dx": 0, "dy": -9000});
    call(client, page, "scroll", &to_top).unwrap();
    says(client, page, "0 top");

    assert_eq!(find(client, page, "NEEDLE", 0), found(1, 6, false));
    let marked = read(client, page, "look");
    for at in 2..=3 {
        assert_eq!(find(client, page, "needle", 1), found(at, 6, false));
    }
    assert_ne!(read(client, page, "look"), marked, "another one is current");
    assert_eq!(find(client, page, "needle", 1), found(4, 6, false));
    says(client, page, "0 low");
    // It looks from what is in view, where the current one is.
    assert_eq!(find(client, page, "needle", 0), found(4, 6, false));
    for at in [5, 6, 1] {
        assert_eq!(find(client, page, "needle", 1), found(at, 6, false));
    }
    says(client, page, "0 top");
    assert_eq!(find(client, page, "needle", -1), found(6, 6, false));
    says(client, page, "0 low");

    // As it is drawn, across elements and lines of its source.
    assert_eq!(
        find(client, page, "quick needle and", 0),
        found(1, 1, false)
    );
    says(client, page, "0 top");
    let exact = json!({"text": "Needle", "exact": true, "step": 0});
    let exact = call(client, page, "find", &exact).unwrap();
    assert_eq!(exact, found(1, 1, false));
    assert_eq!(find(client, page, "hidden", 0), found(0, 0, false));
    assert_eq!(find(client, page, "typed", 0), found(0, 0, false));

    find(client, page, "quick", 0);
    says(client, page, "0 top");
    assert_eq!(find(client, page, "", 0), found(0, 0, false));
    // A picture from before the search could be of a page that was not drawn to
    // its end, or still moved, and would then be equal to none that comes later.
    for one in [page, other] {
        call(client, one, "scroll", &to_top).unwrap();
    }
    let clean = until_same("no trace of it", || {
        (read(client, page, "look"), read(client, other, "look"))
    });
    assert_ne!(marked, clean, "the marks are drawn");
}

#[test]
#[ignore = "needs a browser, named by CHROME"]
fn a_page_is_looked_through_again_wherever_it_goes() {
    let mut here = Here::new();
    let page = here.open("find");
    let site = here.site.clone();
    let client = &mut here.client;
    says(client, page, "0 top");
    assert_eq!(find(client, page, "quick", 0), found(1, 1, false));
    let away = json!({"url": format!("{site}bare")});
    call(client, page, "navigate", &away).unwrap();
    until("the other page", || {
        (find(client, page, "nothing", 1) == found(1, 1, false)).then_some(())
    });
    assert_eq!(find(client, page, "quick", 1), found(0, 0, false));
    call(client, page, "reload", &json!({})).unwrap();
    until("the same page anew", || {
        (find(client, page, "nothing", 0) == found(1, 1, false)).then_some(())
    });
    for (text, step) in [("a\nb", 0), (&*"x".repeat(513), 0), ("a", 2)] {
        let asked = json!({"text": text, "exact": false, "step": step});
        assert!(call(client, page, "find", &asked).is_err(), "{asked}");
    }
}

#[test]
#[ignore = "needs a browser, named by CHROME"]
fn a_large_page_says_that_there_is_more() {
    let mut here = Here::new();
    let page = here.open("large");
    let client = &mut here.client;
    says(client, page, "large");
    let asked = find(client, page, "needle", 0);
    assert_eq!((&asked["at"], &asked["more"]), (&json!(1), &json!(true)));
    assert!(asked["of"].as_u64() <= Some(10_000), "{asked}");
    let next = find(client, page, "needle", 1);
    assert_eq!((&next["at"], &next["more"]), (&json!(2), &json!(true)));
}

/// The lines that a search of everything finds.
fn searched(server: &Server, text: &str) -> Vec<String> {
    let said = phux(server, &["search", text, "--json"]);
    // It ends as one that failed when there is nothing.
    let said: Value = serde_json::from_str(&said.out).unwrap();
    let hits = said["hits"].as_array().unwrap();
    hits.iter()
        .map(|hit| hit["text"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
#[ignore = "needs a browser, named by CHROME"]
fn a_search_of_everything_finds_words_in_pages() {
    let mut here = Here::new();
    let page = here.open("find");
    says(&mut here.client, page, "0 top");
    // A page that is slow gives its text to the next search.
    until("the line of the page", || {
        let lines = searched(&here.server, "quick needle");
        (lines == ["The quick needle and more"]).then_some(())
    });
    assert_eq!(searched(&here.server, "hidden needle"), [""; 0]);
    until("both frames", || {
        (searched(&here.server, "framed needle").len() == 2).then_some(())
    });
    assert_eq!(title(&here.client, page).as_deref(), Some("0 top"));
}

#[test]
fn a_search_of_everything_finds_words_in_documents() {
    let server = Server::new();
    let _client = with_sh(&server);
    let show = |name: &str, text: &[u8]| {
        let path = server.home.path().join(name);
        std::fs::write(&path, text).unwrap();
        let path = path.to_str().unwrap().to_owned();
        phux(&server, &["show", "--session", "work", &path]).ok();
    };
    show("plan.md", b"# One\n\nA *needle* in a plan\n");
    show("a.json", b"{\"needle\": 1}");
    let finds = |all: &[&str]| {
        until("the lines", || {
            let mut lines = searched(&server, "needle");
            lines.sort();
            (lines == all).then_some(())
        });
    };
    finds(&["A *needle* in a plan", "{\"needle\": 1}"]);
    show("plan.md", b"nothing any more");
    finds(&["{\"needle\": 1}"]);
}

/// Whoever looked for something may have lost their connection, and nobody else
/// knows that the marks are theirs.
#[test]
#[ignore = "needs a browser, named by CHROME"]
fn nothing_stays_marked_once_nobody_looks() {
    let mut here = Here::new();
    let page = here.open("find");
    // The same page, in which nobody looks for anything: a picture from before
    // the search could be of a page that was not drawn to its end.
    let other = here.open("find");
    let client = &mut here.client;
    for one in [page, other] {
        says(client, one, "0 top");
        let stream = look(client, one, "image/png", pixels(400, 300, 100));
        picture_of(client, stream, (400, 300));
    }
    let both = |client: &mut Client| (read(client, page, "look"), read(client, other, "look"));
    until_same("the same page twice", || both(client));
    assert_eq!(find(client, page, "quick", 0), found(1, 1, false));
    until("a mark", || {
        let (marked, clean) = both(client);
        (marked != clean).then_some(())
    });
    here.join();
    let client = &mut here.client;
    // Whoever comes back at once still has them.
    look(client, page, "image/png", pixels(400, 300, 100));
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end {
        let (marked, clean) = both(client);
        assert!(marked != clean, "the marks are gone");
    }
    here.join();
    let client = &mut here.client;
    until_same("no trace of it", || both(client));
}

/// The film goes along with a page that is scrolled, on a dense display too, and
/// a click is where it was made.
#[test]
#[ignore = "needs a browser, named by CHROME"]
fn whoever_goes_to_a_match_sees_it() {
    let mut here = Here::new();
    let page = here.open("deep");
    let client = &mut here.client;
    says(client, page, "deep");
    for (scale, width, height) in [(100, 400, 300), (200, 800, 600)] {
        // To the top by a search: the page is there when that is answered. A
        // wheel still plays then, and takes the page from the match again.
        assert_eq!(find(client, page, "above", 0), found(1, 1, false));
        assert_eq!(find(client, page, "", 0), found(0, 0, false));
        let stream = look(client, page, "image/png", pixels(width, height, scale));
        picture_of(client, stream, (width, height));
        assert_eq!(find(client, page, "needle", 0), found(1, 1, false));
        // The top is white but for its word, and far smaller.
        until("the clouds", || {
            (picture(client, stream).len() > 100_000).then_some(())
        });
        let click = json!({"x": width / 2, "y": height / 2});
        call(client, page, "click", &click).unwrap();
        says(client, page, "200 150");
        call(client, page, "click", &json!({"x": 40, "y": 60})).unwrap();
        says(client, page, if scale == 100 { "40 60" } else { "20 30" });
        client.send(ViewClose { stream });
    }
}
