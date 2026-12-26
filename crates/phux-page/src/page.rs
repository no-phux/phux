//! One page, from its browser's start to its end.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use phux_core::block::{BlockKey, Opaque, Outcome, RunId};
use phux_protocol::input::InputEvent;
use phux_protocol::v2::terminal::read_event;
use phux_resource::creator::{
    Activity, Call, CallFailed, Input, InputVerdict, NewSnapshot, Report, Size, SizeUnit, Start,
    StartFailed, Status, Stop, Tag,
};
use serde_json::{Value, json};
use tokio::process::Child;
use tokio::sync::mpsc;

use crate::browser;
use crate::declare::{FORMAT, JPEG, Options, PICTURE, PNG, SHARP};
use crate::keys::{self, Pointer};
use crate::methods;
use crate::tools::{Event, Tools};

mod film;

use film::{Outlet, Pace};

/// Which page: its block and its run.
pub(crate) type Key = (BlockKey, RunId);

/// What a page is told.
#[derive(Debug)]
pub(crate) enum Order {
    Input(Input),
    Size(Size),
    Watched(Tag, bool),
    /// A method, to be answered with the same number.
    Call(u64, Box<Call>),
    /// The server has the picture that was given it last.
    Taken(Tag),
    /// The server came back, and knows nothing of what was shown.
    Again,
    Stop(Stop),
    /// A picture that the page itself asked for.
    Drawn(Tag, Vec<u8>),
}

/// What a page says.
#[derive(Debug)]
pub(crate) enum Said {
    Started(Result<(), StartFailed>),
    Report(Report),
    /// A picture. The next one of that output waits for [`Order::Taken`].
    Picture(Tag, NewSnapshot),
    Answer(u64, Result<Opaque, CallFailed>),
    Over(Outcome),
}

/// Where a page says it, under its name.
#[derive(Debug, Clone)]
pub(crate) struct Voice {
    pub(crate) key: Key,
    pub(crate) to: mpsc::UnboundedSender<(Key, Said)>,
}

impl Voice {
    pub(crate) fn say(&self, said: Said) {
        // Nobody hears it when this program ends.
        let _ = self.to.send((self.key, said));
    }
}

/// How large a page is until somebody shows it.
const SIZE: Size = Size {
    width: 1280,
    height: 800,
    unit: SizeUnit::Pixels,
    cell: None,
    scale: None,
};
/// How long a browser has to come up.
const STARTS_WITHIN: Duration = Duration::from_secs(20);
/// What the page calls when it gets another title: the browser says nothing then.
const TITLE: &str = "phuxTitle";
/// The world of phux's own script, which the page's scripts do not see.
const WORLD: &str = "phux";
const SAYS_TITLE: &str = "(() => { if (self !== top) return; let was; \
    const say = () => { if (document.title !== was) phuxTitle(was = document.title); }; \
    const looks = new MutationObserver(() => { if (!document.head) return; looks.disconnect(); \
    looks.observe(document.head, {childList: true, subtree: true, characterData: true}); say(); }); \
    looks.observe(document, {childList: true, subtree: true}); })()";
/// Pixels of the picture for each point of the page.
pub(crate) fn dense(size: &Size) -> f64 {
    f64::from(size.scale.unwrap_or(100)) / 100.0
}

struct Page {
    tools: Rc<Tools>,
    voice: Voice,
    orders: mpsc::UnboundedSender<Order>,
    size: Size,
    pointer: Pointer,
    typed: Option<Instant>,
    outlets: [Outlet; 2],
    /// The picture is this many times smaller than it should be, since a whole
    /// one is too large to send.
    shrunk: u32,
    pace: Pace,
    /// The page's own target. All others are windows it opened.
    target: String,
    status: Status,
    url: String,
    is_broken: bool,
}

/// Start a page, carry out what it is told, and say what it shows, until it
/// ends.
pub(crate) async fn run(
    start: Start,
    home: PathBuf,
    voice: Voice,
    orders: mpsc::UnboundedSender<Order>,
    mut told: mpsc::UnboundedReceiver<Order>,
) {
    let begun = tokio::time::timeout(STARTS_WITHIN, begin(&start, &home, &voice, orders)).await;
    let begun = begun.unwrap_or_else(|_| Err("the browser does not answer".to_owned()));
    let (mut page, mut events, mut child) = match begun {
        Ok(begun) => begun,
        Err(why) => {
            let failed = StartFailed {
                stage: "browser".to_owned(),
                errno: None,
                why,
            };
            voice.say(Said::Started(Err(failed)));
            drop(std::fs::remove_dir_all(&home));
            return;
        }
    };
    voice.say(Said::Started(Ok(())));
    page.tell_status();
    let (mut stopped, mut is_asked) = (None, false);
    loop {
        let due = page.due();
        tokio::select! {
            event = events.recv() => match event {
                Some(event) => page.happened(event).await,
                None => break,
            },
            Some(order) = told.recv() => {
                if let Order::Stop(how) = order {
                    is_asked = true;
                    stopped = Some(end_by(&page.tools, &mut child, how));
                } else {
                    page.does(order).await;
                }
            }
            () = until(due) => page.film_if_due().await,
            () = until(stopped) => {
                stopped = None;
                drop(child.start_kill());
            }
        }
        page.shows();
    }
    let ended = child.wait().await;
    let outcome = match ended.ok().and_then(|status| status.code()) {
        _ if page.is_broken => Outcome::Finished { ok: false },
        _ if is_asked => Outcome::Finished { ok: true },
        Some(code) => Outcome::Exited { code },
        None => Outcome::Finished { ok: false },
    };
    voice.say(Said::Over(outcome));
    drop(std::fs::remove_dir_all(&home));
}

async fn until(due: Option<Instant>) {
    match due {
        Some(due) => tokio::time::sleep_until(due.into()).await,
        None => std::future::pending().await,
    }
}

/// End the browser in the way that was asked, and say when it has to be gone.
fn end_by(tools: &Tools, child: &mut Child, how: Stop) -> Instant {
    match how {
        Stop::Ask { within_ms } => {
            tools.say("Browser.close", &json!({}));
            Instant::now() + Duration::from_millis(within_ms.into())
        }
        Stop::Now => {
            drop(child.start_kill());
            Instant::now()
        }
    }
}

type Begun = (Page, mpsc::UnboundedReceiver<Event>, Child);

async fn begin(
    start: &Start,
    home: &PathBuf,
    voice: &Voice,
    orders: mpsc::UnboundedSender<Order>,
) -> Result<Begun, String> {
    let options: Options = serde_json::from_slice(&start.options.bytes)
        .map_err(|why| format!("its options are not right: {why}"))?;
    std::fs::create_dir_all(home).map_err(|why| format!("no folder for its profile: {why}"))?;
    let started = browser::start(&options, home)?;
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
    let before = [
        ("Page.enable", json!({})),
        ("Inspector.enable", json!({})),
        ("Runtime.enable", json!({})),
        ("Target.setDiscoverTargets", json!({"discover": true})),
        // It is typed into though no window has the keyboard.
        (
            "Emulation.setFocusEmulationEnabled",
            json!({"enabled": true}),
        ),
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
        // Chromium 161 crashes when a page goes somewhere before it has the focus, so each has its answer first.
        tools.ask(method, params).await?;
    }
    let outlets = (
        Outlet::new(PICTURE, JPEG, "jpeg"),
        Outlet::new(SHARP, PNG, "png"),
    );
    let (Some(picture), Some(sharp)) = outlets else {
        return Err("its outputs have no name".to_owned());
    };
    let url = saved_url(start).unwrap_or(options.url);
    let url = methods::address(&url);
    let page = Page {
        tools,
        voice: voice.clone(),
        orders,
        size: start.size.unwrap_or(SIZE),
        pointer: Pointer::default(),
        typed: None,
        outlets: [picture, sharp],
        shrunk: 1,
        pace: Pace::new(Instant::now()),
        target,
        status: Status {
            title: Some(line(&url)),
            note: Some(line(&url)),
            activity: Activity::Working,
            ..Status::default()
        },
        url: String::new(),
        is_broken: false,
    };
    page.fits();
    page.tools.say("Page.navigate", &json!({"url": url}));
    Ok((page, events, started.child))
}

/// Where an earlier run of it was.
fn saved_url(start: &Start) -> Option<String> {
    let saved: Value = serde_json::from_slice(&start.saved.as_ref()?.bytes).ok()?;
    Some(saved["url"].as_str()?.to_owned())
}

/// One line, and no more of it than a status may have.
fn line(text: &str) -> String {
    let most = phux_resource::creator::MAX_STATUS_TEXT_BYTES;
    let mut line: String = text.chars().filter(|c| !c.is_control()).collect();
    while line.len() > most {
        line.pop();
    }
    line
}

impl Page {
    async fn does(&mut self, order: Order) {
        match order {
            Order::Input(input) => self.typed(&input),
            Order::Size(size) if size != self.size => {
                self.size = size;
                self.shrunk = 1;
                self.fits();
                self.film().await;
            }
            Order::Watched(output, watched) => {
                for one in self.outlets.iter_mut().filter(|one| one.output == output) {
                    one.is_watched = watched;
                    one.given.clear();
                }
                self.film().await;
            }
            Order::Call(request, call) => self.asked(request, *call),
            Order::Taken(output) => self.outlet(&output).is_busy = false,
            Order::Again => {
                for one in &mut self.outlets {
                    one.is_busy = false;
                    one.is_watched = false;
                    one.given.clear();
                }
                self.film().await;
                self.tell_status();
            }
            Order::Drawn(output, body) => self.outlet(&output).newest = Some(body.into()),
            Order::Size(_) | Order::Stop(_) => {}
        }
    }

    /// Lay the page out for the size it is shown in.
    fn fits(&self) {
        let dense = dense(&self.size);
        let points = |pixels: u32| (f64::from(pixels) / dense).round().max(1.0);
        let (width, height) = (points(self.size.width), points(self.size.height));
        let whole = json!({"x": 0, "y": 0, "width": width, "height": height, "scale": 1});
        let size = json!({
            "width": width, "height": height, "deviceScaleFactor": dense, "mobile": false,
            // Without this the film has only one pixel for each point.
            "viewport": whole,
        });
        self.tools.say("Emulation.setDeviceMetricsOverride", &size);
    }

    async fn happened(&mut self, event: Event) {
        let about = event.about;
        match event.name.as_str() {
            "Page.screencastFrame" => self.filmed(&about).await,
            "Target.targetCreated" | "Target.targetInfoChanged" => {
                self.target_is(&about["targetInfo"]);
            }
            "Target.targetDestroyed" if about["targetId"] == json!(self.target) => {
                self.tools.say("Browser.close", &json!({}));
            }
            "Runtime.bindingCalled" if about["name"] == TITLE => {
                self.is_called(about["payload"].as_str().unwrap_or_default());
                self.tell_status();
            }
            // What a page logs would stay in its memory.
            "Runtime.consoleAPICalled" => {
                let group = json!({"objectGroup": "console"});
                self.tools.say("Runtime.releaseObjectGroup", &group);
            }
            // It can be started again, at the same address.
            "Inspector.targetCrashed" => {
                self.is_broken = true;
                self.tools.say("Browser.close", &json!({}));
            }
            "Page.frameStartedLoading" if self.is_whole(&about) => self.busy(true),
            "Page.frameStoppedLoading" if self.is_whole(&about) => self.busy(false),
            // Nobody sees what it asks, and until it has an answer the page
            // does nothing.
            "Page.javascriptDialogOpening" => {
                let kind = about["type"].as_str();
                let accept = matches!(kind, Some("alert" | "beforeunload"));
                let answer = json!({"accept": accept});
                self.tools.say("Page.handleJavaScriptDialog", &answer);
            }
            _ => {}
        }
    }

    /// Whether this is about the page and not about a frame in it. The two
    /// have the same name.
    fn is_whole(&self, about: &Value) -> bool {
        about["frameId"] == json!(self.target)
    }

    /// What a window of the browser is called and where it is.
    fn target_is(&mut self, info: &Value) {
        let url = info["url"].as_str().unwrap_or_default();
        if info["targetId"] == json!(self.target) {
            if self.url.is_empty() && url == "about:blank" {
                // The empty page that the browser begins with.
                return;
            }
            if self.url != url {
                if self.url.is_empty() {
                    // It never goes back to that page.
                    self.tools.say("Page.resetNavigationHistory", &json!({}));
                }
                url.clone_into(&mut self.url);
                let saved = Opaque {
                    format: FORMAT.into(),
                    bytes: json!({"url": url}).to_string().into_bytes().into(),
                };
                self.voice.say(Said::Report(Report::BlockKeep { saved }));
            }
            self.status.note = Some(line(url));
            self.is_called(info["title"].as_str().unwrap_or_default());
            self.tell_status();
            return;
        }
        // It opened another window, and there is only this one.
        let is_ours = info["openerId"] == json!(self.target) && info["type"] == "page";
        if is_ours && !matches!(url, "" | "about:blank") {
            self.tools.say("Page.navigate", &json!({"url": url}));
            let other = json!({"targetId": info["targetId"]});
            self.tools.say("Target.closeTarget", &other);
        }
    }

    /// One without a title is called by its address.
    fn is_called(&mut self, title: &str) {
        let title = if title.is_empty() { &self.url } else { title };
        self.status.title = Some(line(title));
    }

    fn busy(&mut self, is_busy: bool) {
        let activity = if is_busy {
            Activity::Working
        } else {
            Activity::Idle
        };
        if std::mem::replace(&mut self.status.activity, activity) != activity {
            self.tell_status();
        }
    }

    fn tell_status(&self) {
        let status = Report::BlockStatus(self.status.clone());
        self.voice.say(Said::Report(status));
    }

    /// Carry out what a person did, and say so if they gave it a name.
    fn typed(&mut self, input: &Input) {
        let verdict = self.takes(input);
        if let Some(operation) = input.operation {
            self.voice
                .say(Said::Report(Report::InputTaken { operation, verdict }));
        }
    }

    fn takes(&mut self, input: &Input) -> InputVerdict {
        let Some(event) = read_event(&input.body.0) else {
            return InputVerdict::Refused {
                why: "that is no key and no pointer".to_owned(),
            };
        };
        let now = Instant::now();
        let quiet = input.quiet_ms.map(|ms| Duration::from_millis(ms.into()));
        if quiet.is_some_and(|quiet| self.typed.is_some_and(|at| now - at < quiet)) {
            return InputVerdict::NotTaken;
        }
        let asks = match event {
            InputEvent::Key(key) => {
                self.typed = Some(now);
                keys::key(&key)
            }
            InputEvent::Mouse(mouse) => self.pointer.did(&mouse, dense(&self.size), now),
            InputEvent::Paste(paste) => {
                let text = String::from_utf8_lossy(&paste.data).into_owned();
                vec![("Input.insertText", json!({"text": text}))]
            }
            // It always thinks it has the keyboard.
            _ => Vec::new(),
        };
        for (method, params) in asks {
            self.tools.say(method, &params);
        }
        InputVerdict::Taken
    }

    fn asked(&self, request: u64, call: Call) {
        let (tools, voice, size) = (self.tools.clone(), self.voice.clone(), self.size);
        tokio::task::spawn_local(async move {
            let answer = methods::carry_out(&tools, &size, &call).await;
            voice.say(Said::Answer(request, answer));
        });
    }
}
