//! A page that moves all the time, beside twenty terminals and over lines of
//! several kinds.

use std::time::{Duration, Instant};

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::BlockKey;
use phux_protocol::ids::StreamId;
use phux_protocol::input::key::{ModSet, PhysicalKey};
use phux_protocol::v2::client::{ViewClose, ViewShown};

use super::{Here, key, look, pixels};
use crate::client::Client;
use crate::life::{command, made};
use crate::moving::{HERE, Line, middle};

/// Clouds that change 30 times a second, until a key makes all of it white,
/// and the next key brings them back.
pub(super) const PAGE: &str = "<!doctype html><title>moves</title>\
    <body style='margin:0;overflow:hidden'><canvas id=c width=160 height=100 \
    style='width:100vw;height:100vh;display:block'></canvas><script>\
    const on = c.getContext('2d'); let moves = true;\
    const clouds = Array.from({length: 9}, () => {\
    const all = on.createImageData(160, 100);\
    for (let n = 0; n < all.data.length; n++) all.data[n] = n % 4 == 3 ? 255 : Math.random() * 256;\
    return all});\
    let n = 0; setInterval(() => { if (moves) on.putImageData(clouds[n++ % 9], 0, 0) }, 33);\
    onkeydown = () => { moves = !moves; if (!moves) on.clearRect(0, 0, 160, 100) }</script>";

/// A picture without clouds is far smaller than this, and one with them larger.
const WHITE: usize = 20_000;

/// The size of the next picture that came, which is said to be shown.
fn shown(client: &mut Client) -> Option<usize> {
    let newest = client.newest.pop_front()?;
    let stream = newest.stream;
    let cut = client.views[&stream].cuts;
    client.send(ViewShown { stream, cut });
    Some(newest.body.len())
}

/// Until a picture of such a size was shown. Several may have come before anybody
/// looked, and a page that stands still sends no more after them.
fn until_shown(client: &mut Client, so: impl Fn(usize) -> bool) {
    loop {
        while let Some(size) = shown(client) {
            if so(size) {
                return;
            }
        }
        client.hear();
    }
}

/// The sizes of what comes for so long.
fn plays(client: &mut Client, lasts: Duration) -> Vec<usize> {
    let end = Instant::now() + lasts;
    let mut sizes = Vec::new();
    while Instant::now() < end {
        client.hear();
        sizes.extend(shown(client));
    }
    sizes
}

/// How long a key to a terminal takes there and back.
fn beside(client: &mut Client, shell: StreamId, times: std::ops::Range<u32>) -> Duration {
    let mut took: Vec<_> = times
        .map(|n| {
            let key = format!("key {n}.\n");
            let began = Instant::now();
            client.type_in(shell, &key);
            while !client.views[&shell].text().contains(key.trim()) {
                client.hear();
                shown(client);
            }
            began.elapsed()
        })
        .collect();
    middle(&mut took)
}

/// How long it takes until a key to the page is seen in a picture of it.
pub fn seen(client: &mut Client, page: StreamId) -> Duration {
    client.newest.retain(|newest| newest.stream == page);
    // One that was just opened takes no key yet.
    until_shown(client, |size| size >= WHITE);
    let mut took: Vec<_> = (0..10)
        .map(|n| {
            let began = Instant::now();
            key(client, page, PhysicalKey::X, ModSet::empty(), Some("x"));
            until_shown(client, |size| (size < WHITE) == (n % 2 == 0));
            began.elapsed()
        })
        .collect();
    middle(&mut took)
}

/// What one client had at the end of its line.
#[derive(Debug)]
struct Had {
    a_second: usize,
    bytes: usize,
    key_beside: Duration,
    key_seen: Duration,
}

fn sits(here: &Here, line: Line, page: BlockKey, shell: BlockKey) -> Had {
    let lasts = Duration::from_secs(4);
    let near = line.to(&here.server.socket(), here.server.home.path());
    let mut client = Client::new(&near);
    client.watch(here.session);
    let shell = client.open_view(shell, Some((80, 24)));
    let alone = beside(&mut client, shell, 0..9);
    let view = look(&mut client, page, "image/jpeg", pixels(1280, 800, 100));
    // Until it has found out what the line is like.
    plays(&mut client, Duration::from_secs(2));
    let mut sizes = plays(&mut client, lasts);
    let key_beside = beside(&mut client, shell, 9..18).saturating_sub(alone);
    let key_seen = seen(&mut client, view);
    client.send(ViewClose { stream: view });
    client.until("the end", |client| client.views[&view].end.is_some());
    let read = client.read;
    let after = beside(&mut client, shell, 18..19);
    assert!(client.read - read < WHITE, "hidden after {after:?}");
    sizes.sort_unstable();
    Had {
        a_second: sizes.len() / 4,
        bytes: sizes[sizes.len() / 2],
        key_beside,
        key_seen,
    }
}

/// Hidden, it costs nothing, and it is there again for the next who looks.
#[test]
#[ignore = "needs a browser, named by CHROME"]
fn a_page_that_moves_is_as_new_as_its_line_allows() {
    let mut here = Here::new();
    let open = Request::open_tab(here.session, None, &OpenTab::of(command(&["/bin/cat"])));
    let shells: Vec<_> = (0..20).map(|_| made(&here.client.done(&open))).collect();
    let page = here.open("moves");
    let ms = Duration::from_millis;
    let slow = Line {
        per_second: 1e6,
        ..HERE
    };
    let long = Line {
        one_way: ms(75),
        per_second: 50e6,
    };
    let [near, slow, long] =
        [(HERE, 0), (slow, 1), (long, 2)].map(|(line, n)| sits(&here, line, page, shells[n]));
    let all = format!("{near:?}\n{slow:?}\n{long:?}");
    // What this is about: pictures as large as those of a page with a film in it.
    assert!(near.bytes > 100_000, "{all}");
    // Far from what a quiet machine shows, near what a line that lags would.
    assert!(
        near.a_second >= 15 && slow.a_second >= 2 && long.a_second >= 15,
        "{all}"
    );
    assert!(
        near.key_beside < ms(150) && long.key_beside < ms(150),
        "{all}"
    );
    assert!(slow.key_beside < ms(600), "{all}");
    assert!(near.key_seen < ms(400) && long.key_seen < ms(600), "{all}");
    assert!(slow.key_seen < ms(1200), "{all}");
}
