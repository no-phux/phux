//! How a page begins: its browser, what is asked of it, and its address.

use std::collections::BTreeSet;
use std::time::Instant;

use phux_resource::creator::{Activity, Size, SizeUnit, Start, Status, status_line};
use phux_tile::{Hands, Outlet, Program, Voice};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::film::Pace;
use super::shown::{ALONE, HERE, NO_WAY, Shown};
use super::{Film, Page, Place, TITLE};
use crate::address::{EMPTY, FORBIDDEN, HELD, address, outward};
use crate::browser;
use crate::declare::{FORMAT, JPEG, Options, PICTURE, PNG, SHARP};
use crate::keys::Pointer;
use crate::tools::{Event, Tools};

/// How large a page is until somebody shows it.
const SIZE: Size = Size {
    width: 1280,
    height: 800,
    unit: SizeUnit::Pixels,
    cell: None,
    scale: None,
};
/// An address on this computer.
const NEAR: &str = "http://127.0.0.1:50000/";
/// The world of phux's own script, which the page's scripts do not see.
const WORLD: &str = "phux";
const SAYS_TITLE: &str = "(() => { if (self !== top) return; let was; \
    const say = () => { if (document.title !== was) phuxTitle(was = document.title); }; \
    const looks = new MutationObserver(() => { if (!document.head) return; looks.disconnect(); \
    looks.observe(document.head, {childList: true, subtree: true, characterData: true}); say(); }); \
    looks.observe(document, {childList: true, subtree: true}); })()";

pub(super) type Begun = (Page, mpsc::UnboundedReceiver<Event>, Program);

/// Start a browser with one page and let it go to its address.
pub(super) async fn begin(
    start: &Start,
    place: &Place,
    voice: &Voice,
    film: mpsc::UnboundedSender<Film>,
) -> Result<Begun, String> {
    let options = Options::read(&start.options.bytes)?;
    let shown = shown(start, &options);
    let url = match saved_url(start) {
        Some(url) => url,
        None if shown.is_some() => HERE.to_owned(),
        None => address(&options.url)?,
    };
    let is_alone = shown.as_ref().is_some_and(|shown| !shown.has_network);
    let more = if is_alone { &ALONE[..] } else { &[] };
    let home = &place.home;
    std::fs::create_dir_all(home).map_err(|why| format!("no folder for its profile: {why}"))?;
    let started = browser::start(&(place.browser)()?, home, more)?;
    let (tools, events) = Tools::new(started.to, started.from);
    let gone = |_| browser::complaint(home);
    let list = tools
        .ask("Target.getTargets", json!({}))
        .await
        .map_err(gone)?;
    let mut targets = list["targetInfos"].as_array().into_iter().flatten();
    let target = targets.find(|target| target["type"] == "page");
    let target = target.and_then(|target| target["targetId"].as_str());
    let target = target.ok_or("the browser has no page")?.to_owned();
    let joins = json!({"targetId": target, "flatten": true});
    let session = tools.ask("Target.attachToTarget", joins).await?;
    let session = session["sessionId"]
        .as_str()
        .ok_or("its page cannot be reached")?;
    tools.asks_page(session.to_owned());
    hold(&tools, is_alone).await?;
    if let Some(shown) = &shown {
        shown.begin(&tools).await?;
    }
    let before = [
        ("Page.enable", json!({})),
        ("Inspector.enable", json!({})),
        ("Runtime.enable", json!({})),
        ("Target.setDiscoverTargets", json!({"discover": true})),
        // There is nowhere to put them.
        ("Browser.setDownloadBehavior", json!({"behavior": "deny"})),
        (
            "Runtime.addBinding",
            json!({"name": TITLE, "executionContextName": WORLD}),
        ),
        (
            "Page.addScriptToEvaluateOnNewDocument",
            json!({"source": SAYS_TITLE, "worldName": WORLD}),
        ),
    ];
    for (method, params) in before {
        tools.ask(method, params).await?;
    }
    let outlets = (Outlet::new(PICTURE, JPEG), Outlet::new(SHARP, PNG));
    let (Some(picture), Some(sharp)) = outlets else {
        return Err("its outputs have no name".to_owned());
    };
    let page = Page {
        tools,
        voice: voice.clone(),
        film,
        size: start.size.unwrap_or(SIZE),
        pointer: Pointer::default(),
        hands: Hands::default(),
        outlets: [picture, sharp],
        shrunk: 1,
        pace: Pace::new(Instant::now()),
        target,
        status: Status {
            title: status_line(shown.as_ref().map_or(&outward(&url), |shown| &shown.name)),
            note: status_line(&shown.as_ref().map_or_else(|| outward(&url), Shown::note)),
            activity: Activity::Working,
            ..Status::default()
        },
        shown,
        url: String::new(),
        saved: String::new(),
        is_broken: false,
        is_doubted: false,
        ends: None,
    };
    page.fits();
    // One that has nothing to show yet would only load that in the way of what
    // comes.
    if page
        .shown
        .as_ref()
        .is_none_or(|shown| !shown.html.is_empty())
    {
        page.tools.say("Page.navigate", &json!({"url": url}));
    }
    Ok((page, events, started.program))
}

/// See that nothing in this browser goes anywhere but to the web. Its profile
/// says so, and another browser, or an argument for it, may not care.
async fn hold(tools: &Tools, is_alone: bool) -> Result<(), String> {
    // It is typed into though no window has the keyboard. Chromium 161 crashes
    // when a page goes somewhere before it has the focus.
    let focus = json!({"enabled": true});
    tools
        .ask("Emulation.setFocusEmulationEnabled", focus)
        .await?;
    let went = tools
        .ask("Page.navigate", json!({"url": FORBIDDEN}))
        .await?;
    if went["errorText"] != HELD {
        return Err("this browser does not keep pages to web addresses".to_owned());
    }
    if is_alone {
        let went = tools.ask("Page.navigate", json!({"url": NEAR})).await?;
        if !NO_WAY.iter().any(|why| went["errorText"] == **why) {
            return Err("this browser does not keep a page from the network".to_owned());
        }
    }
    let went = tools.ask("Page.navigate", json!({"url": EMPTY})).await?;
    went["errorText"]
        .as_str()
        .map_or(Ok(()), |why| Err(why.to_owned()))
}

/// What a page without an address shows, with the HTML of an earlier run.
fn shown(start: &Start, options: &Options) -> Option<Shown> {
    let saved = start.saved.as_ref();
    let html = saved.filter(|saved| *saved.format != *FORMAT);
    Some(Shown {
        name: options.shown.clone()?,
        html: html.map_or_default(|saved| saved.bytes.clone()),
        has_network: options.network,
        asked: BTreeSet::new(),
    })
}

/// Where an earlier run of it was.
fn saved_url(start: &Start) -> Option<String> {
    let saved = start.saved.as_ref();
    let saved = saved.filter(|saved| *saved.format == *FORMAT)?;
    let saved: Value = serde_json::from_slice(&saved.bytes).ok()?;
    address(saved["url"].as_str()?).ok()
}
