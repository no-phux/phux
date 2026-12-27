//! One page, from its browser's start to its end.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use phux_core::block::{BlockKey, Opaque, Outcome, RunId};
use phux_protocol::input::InputEvent;
use phux_protocol::v2::terminal::read_event;
use phux_resource::creator::{
    Activity, Call, CallFailed, Input, InputVerdict, NewSnapshot, Report, Size, Start, StartFailed,
    Status, Stop, Tag, status_line,
};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::address::is_web;
use crate::browser::Settings;
use crate::declare::FORMAT;
use crate::document::{HTML, WRITE, content, keep};
use crate::folder;
use crate::keys::{self, Pointer};
use crate::methods;
use crate::tools::{Event, Tools};

mod begin;
mod film;
mod shown;

use begin::begin;
use film::{Outlet, Pace};
use shown::{HERE, Shown, is_here};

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
    /// It could not be filmed yet.
    NotFilmed,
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

/// How long a browser has to come up.
const STARTS_WITHIN: Duration = Duration::from_secs(20);
/// One that has nothing left to show has this long to end.
const ENDS_WITHIN: Duration = Duration::from_secs(2);
/// A browser that says nothing for so long is asked whether it is still there.
/// That it answers by itself, whatever its page does.
const SILENT: Duration = Duration::from_secs(10);
/// Then it has this long, also on a computer that is very busy.
const ANSWERS_WITHIN: Duration = Duration::from_secs(20);
/// What the page calls when it gets another title: the browser says nothing then.
const TITLE: &str = "phuxTitle";
/// Where a page runs.
pub(crate) struct Place {
    /// The folder with its profile.
    pub(crate) home: PathBuf,
    pub(crate) browser: Settings,
}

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
    /// It has no address, but was given.
    shown: Option<Shown>,
    status: Status,
    url: String,
    /// The address that another run of it begins at.
    saved: String,
    is_broken: bool,
    /// The browser was asked whether it is there.
    is_doubted: bool,
    /// When the browser is ended, whatever it does.
    ends: Option<Instant>,
}

/// Start a page, carry out what it is told, and say what it shows, until it
/// ends.
pub(crate) async fn run(
    start: Start,
    place: Place,
    voice: Voice,
    orders: mpsc::UnboundedSender<Order>,
    mut told: mpsc::UnboundedReceiver<Order>,
) {
    let home = &place.home;
    let begun = tokio::time::timeout(STARTS_WITHIN, begin(&start, &place, &voice, orders)).await;
    let begun = begun.unwrap_or_else(|_| Err("the browser does not answer".to_owned()));
    let (mut page, mut events, mut program) = match begun {
        Ok(begun) => begun,
        Err(why) => {
            let failed = StartFailed {
                stage: "browser".to_owned(),
                errno: None,
                why,
            };
            tidy(home).await;
            voice.say(Said::Started(Err(failed)));
            return;
        }
    };
    voice.say(Said::Started(Ok(())));
    page.tell_status();
    let mut is_asked = false;
    let tools = page.tools.clone();
    loop {
        let (due, silent) = (page.due(), page.silent());
        tokio::select! {
            () = tools.is_asked() => {}
            event = events.recv() => match event {
                Some(event) => page.happened(event),
                None => break,
            },
            Some(order) = told.recv() => {
                is_asked |= matches!(order, Order::Stop(_));
                page.does(order);
            }
            () = until(due) => page.film_if_due(),
            () = until(silent) => page.doubts(),
            () = until(page.ends) => {
                // One of them may be out of its group, and hold the pipe.
                program.kill();
                break;
            }
        }
        page.shows();
    }
    let ended = program.wait(ENDS_WITHIN).await;
    let outcome = match ended.and_then(|status| status.code()) {
        _ if page.is_broken => Outcome::Finished { ok: false },
        _ if is_asked => Outcome::Finished { ok: true },
        Some(code) => Outcome::Exited { code },
        None => Outcome::Finished { ok: false },
    };
    tidy(home).await;
    voice.say(Said::Over(outcome));
}

/// Before anybody hears that the page is over: who waits for that may end this
/// program then.
async fn tidy(home: &Path) {
    if let Err(why) = folder::remove(home).await {
        tracing::warn!(%why, "the profile of a page is left");
    }
}

async fn until(due: Option<Instant>) {
    match due {
        Some(due) => tokio::time::sleep_until(due.into()).await,
        None => std::future::pending().await,
    }
}

impl Page {
    fn does(&mut self, order: Order) {
        match order {
            Order::Input(input) => self.typed(&input),
            Order::Size(size) if size != self.size => {
                self.size = size;
                self.shrunk = 1;
                self.fits();
                self.film();
            }
            Order::Watched(output, watched) => {
                for one in self.outlets.iter_mut().filter(|one| one.output == output) {
                    one.is_watched = watched;
                    one.given.clear();
                }
                self.film();
            }
            Order::Call(request, call) => self.asked(request, *call),
            Order::Taken(output) => self.outlet(&output).is_busy = false,
            Order::Again => {
                for one in &mut self.outlets {
                    one.is_busy = false;
                    one.is_watched = false;
                    one.given.clear();
                }
                self.film();
                self.tell_status();
            }
            Order::Drawn(output, body) => self.outlet(&output).newest = Some(body.into()),
            Order::NotFilmed => self.film_soon(),
            Order::Stop(Stop::Ask { within_ms }) => {
                self.ends_within(Duration::from_millis(within_ms.into()));
            }
            Order::Stop(Stop::Now) => self.ends = Some(Instant::now()),
            Order::Size(_) => {}
        }
    }

    /// End the browser, in its own way if it does so in time.
    fn ends_within(&mut self, time: Duration) {
        self.tools.say("Browser.close", &json!({}));
        self.ends = Some(Instant::now() + time);
    }

    /// When a browser that owes a word has had its time.
    fn silent(&mut self) -> Option<Instant> {
        let since = self.tools.silent();
        self.is_doubted &= since.is_some();
        let more = if self.is_doubted {
            ANSWERS_WITHIN
        } else {
            Duration::ZERO
        };
        since.map(|since| since + SILENT + more)
    }

    /// Ask a silent browser whether it is there, and then give it up.
    fn doubts(&mut self) {
        if std::mem::replace(&mut self.is_doubted, true) {
            tracing::warn!("a browser does not answer, so it is ended");
            self.is_broken = true;
            self.ends = Some(Instant::now());
        } else {
            self.tools.say("Browser.getVersion", &json!({}));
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

    fn happened(&mut self, event: Event) {
        let about = event.about;
        match event.name.as_str() {
            "Page.screencastFrame" => self.filmed(&about),
            "Fetch.requestPaused" => {
                let is_page = about["resourceType"] == "Document" && self.is_whole(&about);
                if let Some(shown) = &mut self.shown {
                    shown.answer(&self.tools, &about, is_page);
                    self.tell_asked();
                }
            }
            "Network.webSocketCreated" => {
                if let Some(shown) = &mut self.shown {
                    shown.wants(about["url"].as_str().unwrap_or_default());
                    self.tell_asked();
                }
            }
            "Target.targetCreated" | "Target.targetInfoChanged" => {
                self.target_is(&about["targetInfo"]);
            }
            "Target.targetDestroyed" if about["targetId"] == json!(self.target) => {
                self.ends_within(ENDS_WITHIN);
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
                self.ends_within(ENDS_WITHIN);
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
            }
            if is_web(url) && !is_here(url) && self.saved != url {
                url.clone_into(&mut self.saved);
                let saved = Opaque {
                    format: FORMAT.into(),
                    bytes: json!({"url": url}).to_string().into_bytes().into(),
                };
                self.voice.say(Said::Report(Report::BlockKeep { saved }));
            }
            self.status.note = match &self.shown {
                Some(shown) if is_here(url) => status_line(&shown.note()),
                _ => status_line(url),
            };
            self.is_called(info["title"].as_str().unwrap_or_default());
            self.tell_status();
            return;
        }
        // It opened another window, and there is only this one.
        let is_ours = info["openerId"] == json!(self.target) && info["type"] == "page";
        if is_ours && !matches!(url, "" | "about:blank") {
            if is_web(url) {
                self.tools.say("Page.navigate", &json!({"url": url}));
            }
            let other = json!({"targetId": info["targetId"]});
            self.tools.say("Target.closeTarget", &other);
        }
    }

    /// One without a title is called by its address.
    fn is_called(&mut self, title: &str) {
        // Without a title the browser says where it is.
        let is_named = !title.is_empty() && !HERE.contains(title);
        let title = match &self.shown {
            _ if is_named => title,
            Some(shown) if is_here(&self.url) => &shown.name,
            _ => &self.url,
        };
        self.status.title = status_line(title);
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

    /// Say what a page without network asked for, if that is new.
    fn tell_asked(&mut self) {
        let note = self.shown.as_ref().map(Shown::note).unwrap_or_default();
        let note = status_line(&note);
        if is_here(&self.url) && self.status.note != note {
            self.status.note = note;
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

    /// Show other HTML. One that has an address is not to show another's.
    fn written(&mut self, given: Opaque) -> Result<Opaque, CallFailed> {
        let Some(shown) = &mut self.shown else {
            let why = "this page has an address: `navigate` takes it to another".to_owned();
            return Err(CallFailed::Refused { why });
        };
        let given = content(given, &[HTML])?;
        self.voice.say(keep(&given));
        self.saved.clear();
        shown.html = given.bytes;
        shown.asked.clear();
        if is_here(&self.url) {
            // This one stays where it was scrolled to.
            self.tools.say("Page.reload", &json!({}));
        } else {
            self.tools.say("Page.navigate", &json!({"url": HERE}));
        }
        Ok(methods::answer(&json!({})))
    }

    fn asked(&mut self, request: u64, call: Call) {
        if call.method.as_str() == WRITE {
            let answer = self.written(call.args);
            return self.voice.say(Said::Answer(request, answer));
        }
        let is_alone = self.shown.as_ref().is_some_and(|shown| !shown.has_network);
        if is_alone && call.method.as_str() == "navigate" {
            let why = "this page is shown without network".to_owned();
            return self
                .voice
                .say(Said::Answer(request, Err(CallFailed::Refused { why })));
        }
        let (tools, voice, size) = (self.tools.clone(), self.voice.clone(), self.size);
        tokio::task::spawn_local(async move {
            let answer = methods::carry_out(&tools, &size, &call).await;
            voice.say(Said::Answer(request, answer));
        });
    }
}
