//! Looking for text in all of a page, and marking it there.
//!
//! Each frame looks for itself (`find.js`), in a world that the page's scripts
//! do not see, and this counts them as one. The browser draws the marks by a
//! style sheet of its debugging protocol, so nothing is added to the page.
//! Frames count after the page itself, and one that the browser runs apart, as
//! of another site, has a session of its own.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use phux_core::block::Opaque;
use phux_protocol::search::MAX_SEARCH_TEXT;
use phux_protocol::v2::host::TextAsked;
use phux_protocol::v2::host::find::{Asked, Found};
use phux_resource::creator::{Call, CallFailed, Rows};
use phux_tile::given::{answer, args, failed, refused, rows};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tokio::time::{sleep, timeout};

use crate::tools::Tools;

/// Most bytes of what is looked for, as in a search of everything.
pub(crate) const MOST_TEXT: usize = MAX_SEARCH_TEXT;

/// What each frame runs.
const SCRIPT: &str = include_str!("find.js");
/// Its world, which is not that of the title.
const WORLD: &str = "phux find";
/// The desktop app's colours for a light theme, and letters that both can take.
const STYLE: &str = "::highlight(phux-find) { background: #ffeb96; color: #000 } \
    ::highlight(phux-find-now) { background: #ffb020; color: #000 }";
/// Most frames that are looked through, and most that have a session.
const MOST_FRAMES: usize = 32;
const MOST_APART: usize = 16;
/// How long the page has to answer, and a frame in it.
const ANSWERS_WITHIN: Duration = Duration::from_secs(10);
const FRAME_WITHIN: Duration = Duration::from_secs(1);
/// A page that goes elsewhere meanwhile is asked again so much later.
const AGAIN: Duration = Duration::from_millis(100);
/// A search of everything waits 50 ms for each block. A page that is slower
/// answers with what it said last, if it is still the same page.
const READS_WITHIN: Duration = Duration::from_millis(25);
/// Whoever opens their view anew within that is still looking.
const LEAVES_AFTER: Duration = Duration::from_secs(2);

/// What one frame has.
#[derive(Debug, Default, Deserialize)]
struct Seen {
    of: u64,
    more: bool,
    /// The match to go to, unless there is none on that side.
    next: Option<u64>,
    /// The current one is here.
    has: bool,
}

/// One document.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Frame {
    /// The page's own when there is none.
    session: Option<String>,
    id: String,
    /// Another one once the frame went elsewhere.
    document: String,
}

/// What was left in the browser, to be taken away again.
#[derive(Debug, Default)]
struct Marks {
    /// The sessions of frames that run apart, by their targets.
    apart: HashMap<String, String>,
    /// The style sheet of each document that has marks.
    sheets: HashMap<Frame, Option<String>>,
}

/// What looks through one page.
#[derive(Debug)]
pub(crate) struct Finder {
    tools: Rc<Tools>,
    target: String,
    /// One looks at a time.
    marks: Mutex<Marks>,
    /// What the page said last and when, for a search that reads on.
    rows: RefCell<Option<(Instant, Rc<Rows>)>>,
    /// Counts who comes and goes, and every search.
    turn: Cell<u64>,
}

impl Finder {
    pub(crate) fn new(tools: Rc<Tools>, target: String) -> Rc<Self> {
        Rc::new(Self {
            tools,
            target,
            marks: Mutex::default(),
            rows: RefCell::default(),
            turn: Cell::default(),
        })
    }

    /// Somebody looks, or looks for something.
    pub(crate) fn goes_on(&self) {
        self.turn.set(self.turn.get().wrapping_add(1));
    }

    /// Nobody looks any more. Whoever looked for something may have lost their
    /// connection, and ends it no more.
    pub(crate) fn is_left(self: &Rc<Self>) {
        self.goes_on();
        let (me, turn) = (self.clone(), self.turn.get());
        tokio::task::spawn_local(async move {
            sleep(LEAVES_AFTER).await;
            if me.turn.get() == turn {
                me.ends(&mut *me.marks.lock().await).await;
            }
        });
    }

    /// Another page comes.
    pub(crate) fn forgets(&self) {
        self.rows.take();
    }

    /// Answer [`FIND`](phux_protocol::v2::host::FIND).
    pub(crate) async fn finds(&self, call: &Call) -> Result<Opaque, CallFailed> {
        let asked: Asked = args(call)?;
        if asked.text.len() > MOST_TEXT || asked.text.contains('\n') {
            let why = format!("look for one line of at most {MOST_TEXT} bytes");
            return Err(refused(why));
        }
        if !(-1..=1).contains(&asked.step) {
            return Err(refused("a step is -1, 0 or 1".to_owned()));
        }
        self.goes_on();
        let mut marks = self.marks.lock().await;
        if asked.text.is_empty() {
            self.ends(&mut marks).await;
            return Ok(answer(&json!(Found::default())));
        }
        let mut found = self.looks(&mut marks, &asked).await;
        if found.as_ref().is_err_and(|why| why != SILENT) {
            // It may just have gone elsewhere.
            sleep(AGAIN).await;
            found = self.looks(&mut marks, &asked).await;
        }
        drop(marks);
        found.map(|found| answer(&json!(found))).map_err(failed)
    }

    /// Answer [`TEXT`](phux_protocol::v2::host::TEXT).
    pub(crate) async fn reads(self: Rc<Self>, call: &Call) -> Result<Opaque, CallFailed> {
        let TextAsked { up, then } = args(call)?;
        let kept = self.rows.borrow().as_ref().map(|(_, rows)| rows.clone());
        // Whoever reads on wants the text that they began with.
        if let Some(kept) = kept.as_ref().filter(|_| then != 0) {
            return rows(kept, up);
        }
        let me = self.clone();
        let mut reading = tokio::task::spawn_local(async move { me.read().await });
        let read = match (timeout(READS_WITHIN, &mut reading).await, kept) {
            (Ok(read), _) => read,
            // The next search gets what comes of this one.
            (Err(_), Some(kept)) => return rows(&kept, up),
            (Err(_), None) => reading.await,
        };
        let read = read.map_err(|why| failed(why.to_string()))?;
        rows(&*read.map_err(failed)?, up)
    }

    async fn read(&self) -> Result<Rc<Rows>, String> {
        let asked_at = Instant::now();
        let mut marks = self.marks.lock().await;
        // Somebody else who waited had it read meanwhile.
        if let Some((at, rows)) = self.rows.borrow().as_ref()
            && *at > asked_at
        {
            return Ok(rows.clone());
        }
        let mut all = String::new();
        let asked = json!({"what": "text"});
        for (at, frame) in self.frames(&mut marks).await?.0.iter().enumerate() {
            match self.does(frame, &asked).await {
                Ok(text) => {
                    all.push_str(text.as_str().unwrap_or_default());
                    all.push('\n');
                }
                Err(why) if at == 0 => return Err(why),
                Err(_) => {}
            }
        }
        if marks.sheets.is_empty() {
            self.ends(&mut marks).await;
        }
        drop(marks);
        let all = Rc::new(Rows::new(&all));
        self.rows.replace(Some((Instant::now(), all.clone())));
        Ok(all)
    }

    /// Mark all that is there, and go to the one that was asked for.
    async fn looks(&self, marks: &mut Marks, asked: &Asked) -> Result<Found, String> {
        let (frames, mut more) = self.frames(marks).await?;
        marks.sheets.retain(|frame, _| frames.contains(frame));
        let look = json!({
            "what": "look", "text": asked.text, "exact": asked.exact, "step": asked.step,
        });
        let mut seen = Vec::new();
        for (at, frame) in frames.iter().enumerate() {
            self.colours(marks, frame).await;
            let said = self.does(frame, &look).await;
            let said = said.and_then(|said| Seen::deserialize(said).map_err(|why| why.to_string()));
            seen.push(match said {
                Err(why) if at == 0 => return Err(why),
                Err(_) => Seen {
                    more: true,
                    ..Seen::default()
                },
                Ok(said) => said,
            });
        }
        more |= seen.iter().any(|one| one.more);
        let of = seen.iter().map(|one| one.of).sum();
        let to = choose(&seen, asked.step);
        for (at, frame) in frames.iter().enumerate() {
            if seen[at].has && to.is_none_or(|(to, _)| to != at) {
                let _ = self.does(frame, &json!({"what": "leave"})).await;
            }
        }
        let Some((frame, index)) = to else {
            return Ok(Found { at: 0, of, more });
        };
        self.goes(&frames[frame], index).await?;
        let before: u64 = seen[..frame].iter().map(|one| one.of).sum();
        Ok(Found {
            at: before + index + 1,
            of,
            more,
        })
    }

    /// Make that match the current one, and bring it into view through all
    /// frames that it is in.
    async fn goes(&self, frame: &Frame, index: u64) -> Result<(), String> {
        let place = json!({"what": "go", "index": index});
        let place = self.does(frame, &place).await?;
        if place.is_null() {
            // It is not drawn, and so nowhere.
            return Ok(());
        }
        let element = self.runs(frame, &json!({"what": "element"}), false).await?;
        let element = &element["objectId"];
        let into = json!({"objectId": element, "rect": place});
        // It may be gone already, and is still the current one.
        let _ = self.asks(frame, "DOM.scrollIntoViewIfNeeded", into).await;
        let done = json!({"objectId": element});
        let _ = self.asks(frame, "Runtime.releaseObject", done).await;
        Ok(())
    }

    /// Leave no trace in the browser.
    async fn ends(&self, marks: &mut Marks) {
        for (frame, sheet) in marks.sheets.drain() {
            let _ = self.does(&frame, &json!({"what": "end"})).await;
            if let Some(sheet) = sheet {
                let none = json!({"styleSheetId": sheet, "text": ""});
                let _ = self.asks(&frame, "CSS.setStyleSheetText", none).await;
            }
            if frame.id == self.target {
                for off in ["CSS.disable", "DOM.disable"] {
                    let _ = self.asks(&frame, off, json!({})).await;
                }
            }
        }
        for (_, session) in marks.apart.drain() {
            let gone = json!({"sessionId": session});
            self.tools.say("Target.detachFromTarget", &gone);
        }
    }

    /// The page and the frames in it, and whether there are more.
    async fn frames(&self, marks: &mut Marks) -> Result<(Vec<Frame>, bool), String> {
        let list = self.tools.ask("Target.getTargets", json!({})).await?;
        let targets = list["targetInfos"].as_array().into_iter().flatten();
        let targets = targets.filter(|target| target["type"] == "iframe");
        let targets: Vec<_> = targets.filter_map(|one| one["targetId"].as_str()).collect();
        marks.apart.retain(|target, _| targets.contains(&&**target));
        let mut is_more = targets.len() > MOST_APART;
        let mut sessions = vec![None];
        for target in targets.into_iter().take(MOST_APART) {
            if !marks.apart.contains_key(target) {
                let joins = json!({"targetId": target, "flatten": true});
                let joined = self.tools.ask("Target.attachToTarget", joins).await;
                // It went meanwhile.
                let Ok(joined) = joined else { continue };
                let Some(session) = joined["sessionId"].as_str() else {
                    continue;
                };
                marks.apart.insert(target.to_owned(), session.to_owned());
            }
            sessions.push(marks.apart.get(target).cloned());
        }
        let mut frames = Vec::new();
        for session in sessions {
            let tree = self
                .tools
                .ask_in(session.as_deref(), "Page.getFrameTree", json!({}));
            let within = if session.is_none() {
                ANSWERS_WITHIN
            } else {
                FRAME_WITHIN
            };
            match timeout(within, tree).await {
                Ok(Ok(tree)) => within_tree(&tree["frameTree"], session.as_ref(), &mut frames),
                _ if session.is_some() => is_more = true,
                Ok(Err(why)) => return Err(why),
                Err(_) => return Err(SILENT.to_owned()),
            }
        }
        is_more |= frames.len() > MOST_FRAMES;
        frames.truncate(MOST_FRAMES);
        Ok((frames, is_more))
    }

    /// Have the browser draw the marks of this document. One that can have no
    /// style is still looked through.
    async fn colours(&self, marks: &mut Marks, frame: &Frame) {
        if marks.sheets.contains_key(frame) {
            return;
        }
        for on in ["DOM.enable", "CSS.enable"] {
            let _ = self.asks(frame, on, json!({})).await;
        }
        let of = json!({"frameId": frame.id});
        let sheet = self.asks(frame, "CSS.createStyleSheet", of).await;
        let sheet = sheet.ok().and_then(|sheet| {
            let id = sheet["styleSheetId"].as_str()?;
            Some(id.to_owned())
        });
        if let Some(sheet) = &sheet {
            let style = json!({"styleSheetId": sheet, "text": STYLE});
            let _ = self.asks(frame, "CSS.setStyleSheetText", style).await;
        }
        marks.sheets.insert(frame.clone(), sheet);
    }

    async fn asks(&self, frame: &Frame, method: &str, params: Value) -> Result<Value, String> {
        let within = if frame.id == self.target {
            ANSWERS_WITHIN
        } else {
            FRAME_WITHIN
        };
        let asks = self.tools.ask_in(frame.session.as_deref(), method, params);
        timeout(within, asks)
            .await
            .unwrap_or_else(|_| Err(SILENT.to_owned()))
    }

    /// What the script says to that.
    async fn does(&self, frame: &Frame, asked: &Value) -> Result<Value, String> {
        let mut said = self.runs(frame, asked, true).await?;
        Ok(said["value"].take())
    }

    async fn runs(&self, frame: &Frame, asked: &Value, is_value: bool) -> Result<Value, String> {
        // The same one each time, until the frame goes elsewhere.
        let world = json!({"frameId": frame.id, "worldName": WORLD});
        let world = self.asks(frame, "Page.createIsolatedWorld", world).await?;
        let run = json!({
            "functionDeclaration": SCRIPT, "executionContextId": world["executionContextId"],
            "arguments": [{"value": asked}], "returnByValue": is_value,
        });
        let mut said = self.asks(frame, "Runtime.callFunctionOn", run).await?;
        if let Some(why) = said.get("exceptionDetails") {
            let why = why["exception"]["description"].as_str().unwrap_or_default();
            tracing::warn!("looking through a page failed: {why}");
            return Err("this page cannot be looked through".to_owned());
        }
        Ok(said["result"].take())
    }
}

const SILENT: &str = "the page does not answer";

/// The frame of this tree and those in it, in their order.
fn within_tree(tree: &Value, session: Option<&String>, all: &mut Vec<Frame>) {
    let text = |name: &str| {
        let text = tree["frame"][name].as_str().unwrap_or_default();
        text.to_owned()
    };
    all.push(Frame {
        session: session.cloned(),
        id: text("id"),
        document: text("loaderId"),
    });
    for one in tree["childFrames"].as_array().into_iter().flatten() {
        within_tree(one, session, all);
    }
}

/// The frame to go to and the match there: the next one in the frame that has
/// the current one, or else in those after it, and around.
fn choose(seen: &[Seen], step: i8) -> Option<(usize, u64)> {
    let here = seen.iter().position(|one| one.has).unwrap_or(0);
    if let Some(next) = seen.get(here)?.next {
        return Some((here, next));
    }
    let all = seen.len();
    let mut around = (1..=all).map(|by| {
        let by = if step < 0 { all - by } else { by };
        (here + by) % all
    });
    let to = around.find(|at| seen[*at].of > 0)?;
    let first = if step < 0 { seen[to].of - 1 } else { 0 };
    Some((to, first))
}

#[cfg(test)]
mod tests {
    use super::{Seen, choose};

    fn seen(of: u64, next: Option<u64>, has: bool) -> Seen {
        Seen {
            of,
            next,
            has,
            more: false,
        }
    }

    #[test]
    fn it_goes_around_through_every_frame() {
        let none = || seen(0, None, false);
        assert_eq!(choose(&[], 0), None);
        assert_eq!(choose(&[none(), none()], 1), None);
        // All of the page is above what is in view.
        assert_eq!(choose(&[seen(3, None, false)], 0), Some((0, 0)));
        let last = || seen(3, None, true);
        assert_eq!(
            choose(&[last(), none(), seen(2, Some(1), false)], 1),
            Some((2, 0))
        );
        assert_eq!(
            choose(&[seen(3, Some(0), false), none(), last()], 1),
            Some((0, 0))
        );
        assert_eq!(
            choose(&[last(), none(), seen(2, Some(1), false)], -1),
            Some((2, 1))
        );
        assert_eq!(choose(&[seen(5, Some(0), false), last()], -1), Some((0, 4)));
        assert_eq!(choose(&[seen(1, None, true)], -1), Some((0, 0)));
        // Only the one that has it knows what is next.
        assert_eq!(
            choose(&[seen(5, Some(0), false), seen(3, Some(2), true)], 1),
            Some((1, 2))
        );
    }
}
