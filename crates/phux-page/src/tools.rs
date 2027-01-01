//! The browser's debugging protocol, over a pipe.
//!
//! A pipe and no port: everyone on this computer could reach a port, and with
//! it all that a page is signed in to. It also ends the browser with this
//! program, whatever happens to it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncRead, AsyncWrite, AsyncWriteExt as _, BufReader};
use tokio::sync::{Notify, mpsc, oneshot};

/// Something the browser said by itself.
#[derive(Debug)]
pub(crate) struct Event {
    pub(crate) name: String,
    pub(crate) about: Value,
}

type Answer = Result<Value, String>;

/// A browser that says nothing for so long is asked whether it is still there.
/// That it answers by itself, whatever its page does.
const SILENT: Duration = Duration::from_secs(10);
/// Then it has this long, also on a computer that is very busy.
const ANSWERS_WITHIN: Duration = Duration::from_secs(20);

/// What to do about a browser that says nothing.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Silence {
    /// It owes nothing, or still has time.
    Fine,
    /// Ask it whether it is there.
    Doubted,
    /// It was asked, and did not answer.
    Over,
}

/// One browser to ask.
#[derive(Debug)]
pub(crate) struct Tools {
    out: mpsc::UnboundedSender<Vec<u8>>,
    waits: RefCell<HashMap<u64, oneshot::Sender<Answer>>>,
    asked: Cell<u64>,
    /// When it was told something and has said nothing since.
    silent: Cell<Option<Instant>>,
    /// It was asked whether it is there, and has said nothing since.
    is_doubted: Cell<bool>,
    /// Whoever counts its time hears that it begins, whoever asked.
    begins: Notify,
    /// Nothing more comes from it.
    is_gone: Cell<bool>,
    /// The page that is asked, once there is one.
    session: RefCell<Option<String>>,
}

/// Somebody waits for this answer.
struct Waits<'a> {
    of: &'a Tools,
    id: u64,
}

impl Drop for Waits<'_> {
    fn drop(&mut self) {
        self.of.waits.borrow_mut().remove(&self.id);
    }
}

const GONE: &str = "the browser is gone";

impl Tools {
    /// Talk over these two. The events end when the browser does.
    pub(crate) fn new(
        mut to: impl AsyncWrite + Unpin + 'static,
        from: impl AsyncRead + Unpin + 'static,
    ) -> (Rc<Self>, mpsc::UnboundedReceiver<Event>) {
        let (out, mut lines) = mpsc::unbounded_channel::<Vec<u8>>();
        tokio::task::spawn_local(async move {
            while let Some(line) = lines.recv().await {
                if to.write_all(&line).await.is_err() {
                    return;
                }
            }
        });
        let tools = Rc::new(Self {
            out,
            waits: RefCell::default(),
            asked: Cell::new(0),
            silent: Cell::new(None),
            is_doubted: Cell::new(false),
            begins: Notify::new(),
            is_gone: Cell::new(false),
            session: RefCell::default(),
        });
        let (heard, events) = mpsc::unbounded_channel();
        tokio::task::spawn_local(listen(tools.clone(), from, heard));
        (tools, events)
    }

    /// From here on everything is asked of this page.
    pub(crate) fn asks_page(&self, session: String) {
        self.session.replace(Some(session));
    }

    /// When a browser that owes a word has had its time. It answers whatever it
    /// is told, but a page may take its time.
    pub(crate) fn silent_until(&self) -> Option<Instant> {
        let more = if self.is_doubted.get() {
            ANSWERS_WITHIN
        } else {
            Duration::ZERO
        };
        self.silent.get().map(|since| since + SILENT + more)
    }

    /// What to do at `now`. An answer wakes nobody who waited for that time, so
    /// it may have come long ago.
    pub(crate) fn silence(&self, now: Instant) -> Silence {
        if self.silent_until().is_none_or(|until| now < until) {
            Silence::Fine
        } else if self.is_doubted.replace(true) {
            Silence::Over
        } else {
            Silence::Doubted
        }
    }

    /// Until it owes a word again.
    pub(crate) async fn is_asked(&self) {
        self.begins.notified().await;
    }

    /// Ask, and wait for the answer. Whoever gives up waiting leaves nothing.
    pub(crate) async fn ask(&self, method: &str, params: Value) -> Answer {
        self.ask_in(None, method, params).await
    }

    /// The same, of what `session` is about when that is not the page.
    pub(crate) async fn ask_in(
        &self,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> Answer {
        let (send, answer) = oneshot::channel();
        let id = self.say_in(session, method, &params);
        let _waits = Waits { of: self, id };
        if !self.is_gone.get() {
            self.waits.borrow_mut().insert(id, send);
        }
        answer.await.unwrap_or_else(|_| Err(GONE.to_owned()))
    }

    /// Ask without wanting the answer. Everything is carried out in the order
    /// it was asked.
    pub(crate) fn say(&self, method: &str, params: &Value) -> u64 {
        self.say_in(None, method, params)
    }

    fn say_in(&self, session: Option<&str>, method: &str, params: &Value) -> u64 {
        let id = self.asked.get() + 1;
        self.asked.set(id);
        let mut message = json!({"id": id, "method": method, "params": params});
        // The browser itself is asked about its pages.
        let of_browser = ["Target.", "Browser."]
            .iter()
            .any(|of| method.starts_with(of));
        let page = self.session.borrow();
        if let Some(session) = session.or(page.as_deref()).filter(|_| !of_browser) {
            message["sessionId"] = json!(session);
        }
        drop(page);
        let mut line = message.to_string().into_bytes();
        line.push(0);
        if self.silent.get().is_none() {
            self.silent.set(Some(Instant::now()));
            self.begins.notify_one();
        }
        // One that is gone is heard of by the end of its events.
        let _ = self.out.send(line);
        id
    }

    fn hear(&self, line: &[u8]) -> Option<Event> {
        self.silent.set(None);
        self.is_doubted.set(false);
        let mut message: Value = serde_json::from_slice(line).ok()?;
        if let Some(id) = message["id"].as_u64() {
            let wait = self.waits.borrow_mut().remove(&id)?;
            let error = message["error"]["message"].as_str().map(str::to_owned);
            let _ = wait.send(error.map_or_else(|| Ok(message["result"].take()), Err));
            return None;
        }
        Some(Event {
            name: message["method"].as_str()?.to_owned(),
            about: message["params"].take(),
        })
    }
}

async fn listen(
    tools: Rc<Tools>,
    from: impl AsyncRead + Unpin,
    heard: mpsc::UnboundedSender<Event>,
) {
    let mut from = BufReader::with_capacity(256 * 1024, from);
    let mut line = Vec::new();
    while let Ok(1..) = from.read_until(0, &mut line).await {
        if line.pop() != Some(0) {
            break;
        }
        if let Some(event) = tools.hear(&line)
            && heard.send(event).is_err()
        {
            break;
        }
        line.clear();
    }
    tools.is_gone.set(true);
    // Nobody who still waits will hear.
    tools.waits.borrow_mut().clear();
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[tokio::test]
    async fn an_ask_that_is_given_up_leaves_nothing() {
        let here = tokio::task::LocalSet::new();
        let left = here.run_until(async {
            let (_browser, us) = tokio::io::duplex(1024);
            let (from, to) = tokio::io::split(us);
            let (tools, _events) = Tools::new(to, from);
            let asks = tools.ask("Page.captureScreenshot", json!({}));
            let answer = tokio::time::timeout(Duration::from_millis(10), asks).await;
            assert!(answer.is_err());
            tools.waits.borrow().len()
        });
        assert_eq!(left.await, 0);
    }

    /// A method is carried out beside what counts the browser's time, which
    /// may wait for nothing else then.
    #[tokio::test]
    async fn what_a_browser_owes_is_heard_of_whoever_asked() {
        let here = tokio::task::LocalSet::new();
        let asked = here.run_until(async {
            let (_browser, us) = tokio::io::duplex(1024);
            let (from, to) = tokio::io::split(us);
            let (tools, _events) = Tools::new(to, from);
            assert!(tools.silent_until().is_none());
            let asks = tools.clone();
            tokio::task::spawn_local(async move { asks.ask("Page.reload", json!({})).await });
            tools.is_asked().await;
            tools.silent_until()
        });
        assert!(asked.await.is_some());
    }

    /// A page that stands still says nothing after its answer, and nobody
    /// looked at the time again: an upgrade ended such pages.
    #[tokio::test]
    async fn a_browser_that_answered_is_not_given_up() -> std::io::Result<()> {
        let here = tokio::task::LocalSet::new();
        here.run_until(async {
            let (mut browser, us) = tokio::io::duplex(1024);
            let (from, to) = tokio::io::split(us);
            let (tools, _events) = Tools::new(to, from);
            let now = Instant::now();
            let late = now + (SILENT + ANSWERS_WITHIN) * 2;
            for _ in 0..2 {
                let asks = tools.ask("Page.stopScreencast", json!({}));
                let answers = async {
                    let mut asked = Vec::new();
                    BufReader::new(&mut browser)
                        .read_until(0, &mut asked)
                        .await?;
                    assert_eq!(tools.silence(now), Silence::Fine);
                    assert_eq!(tools.silence(late), Silence::Doubted);
                    let id = tools.asked.get();
                    let answer = format!("{{\"id\":{id},\"result\":{{}}}}\0");
                    browser.write_all(answer.as_bytes()).await
                };
                let (answer, wrote) = tokio::join!(asks, answers);
                wrote?;
                assert_eq!(answer, Ok(json!({})));
                assert_eq!(tools.silence(late), Silence::Fine);
            }
            tools.say("Page.stopScreencast", &json!({}));
            assert_eq!(tools.silence(late), Silence::Doubted);
            assert_eq!(tools.silence(late), Silence::Over);
            Ok(())
        })
        .await
    }
}
