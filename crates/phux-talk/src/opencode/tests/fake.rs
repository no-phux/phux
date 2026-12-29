//! A service that answers as `OpenCode` does, and what somebody sees who talks
//! with an agent there.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use phux_protocol::v2::talk::{Cut, Phase};
use serde_json::{Value, json};
use tempfile::{TempDir, tempdir};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Builder;
use tokio::sync::{Notify, mpsc};
use tokio::task::{JoinSet, LocalSet, spawn_local};
use tokio::time::timeout;

use crate::service::Service;
use crate::{Heard, News, Question, Talk, Tested, pair};

pub(super) const ROOT: &str = "ses_1";
pub(super) const PASSWORD: &str = "hunter2";

/// What the service has.
#[derive(Default)]
pub(super) struct World {
    pub(super) password: String,
    /// What it answers, by the method and the path below `/api`.
    pub(super) answers: HashMap<String, (u16, Value)>,
    /// What came with a body, and what was done.
    pub(super) posts: Vec<(String, Value)>,
    /// So many posts are done and get no answer.
    pub(super) cuts: usize,
    /// What was asked without a body.
    pub(super) gets: Vec<String>,
    /// What is not answered before somebody lets it go on.
    holds: HashMap<String, Rc<Held>>,
    /// The first text of each message.
    texts: HashMap<String, Value>,
    streams: Vec<mpsc::UnboundedSender<String>>,
}

/// Something that is asked and waits for its answer.
#[derive(Default)]
pub(super) struct Held {
    came: Notify,
    goes_on: Notify,
}

impl Held {
    /// Wait until it is asked.
    pub(super) async fn is_asked(&self) {
        self.came.notified().await;
    }

    pub(super) fn go_on(&self) {
        self.goes_on.notify_one();
    }
}

pub(super) struct Fake {
    dir: TempDir,
    service: Service,
    pub(super) world: Rc<RefCell<World>>,
    listens: JoinSet<()>,
}

/// Run a test on one thread.
pub(super) fn run<F: Future<Output = Tested>>(test: impl FnOnce(Fake) -> F) -> Tested {
    let runtime = Builder::new_current_thread().enable_all().build()?;
    LocalSet::new().block_on(&runtime, async {
        let dir = tempdir()?;
        let service = Service::at(dir.path().join("service.json"));
        let mut fake = Fake {
            dir,
            service: service.ok_or("no rules")?,
            world: Rc::default(),
            listens: JoinSet::new(),
        };
        let nothing = [
            ("/info", json!({ "version": "2.6.7" })),
            (
                "/session/ses_1",
                json!({ "data": { "id": ROOT, "title": "A talk", "location": { "directory": "/a" } } }),
            ),
            ("/session/active", json!({ "data": {} })),
            ("/session/ses_1/permission", json!({ "data": [] })),
            ("/session/ses_1/form", json!({ "data": [] })),
            ("/session/ses_1/inbox", json!({ "data": [] })),
        ];
        for (path, answer) in nothing {
            fake.has(path, answer);
        }
        fake.says(json!([]));
        fake.start(PASSWORD).await?;
        test(fake).await
    })
}

impl Fake {
    fn file(&self) -> PathBuf {
        self.dir.path().join("service.json")
    }

    /// Start it, as another process with another address.
    pub(super) async fn start(&mut self, password: &str) -> Tested {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        self.world.borrow_mut().password = password.to_owned();
        let world = Rc::clone(&self.world);
        self.listens = JoinSet::new();
        self.listens.spawn_local(async move {
            while let Ok((stream, _)) = listener.accept().await {
                spawn_local(serve(stream, Rc::clone(&world)));
            }
        });
        let text = json!({ "url": format!("http://{address}"), "password": password,
            "pid": std::process::id() });
        fs::write(self.file(), text.to_string())?;
        fs::set_permissions(self.file(), Permissions::from_mode(0o600))?;
        Ok(())
    }

    pub(super) fn stop(&mut self) -> Tested {
        self.listens = JoinSet::new();
        self.world.borrow_mut().streams.clear();
        fs::remove_file(self.file())?;
        Ok(())
    }

    /// End the stream alone.
    pub(super) fn hang_up(&self) {
        self.world.borrow_mut().streams.clear();
    }

    pub(super) fn answers(&self, asked: &str, status: u16, answer: Value) {
        let answer = (status, answer);
        self.world
            .borrow_mut()
            .answers
            .insert(asked.to_owned(), answer);
    }

    pub(super) fn has(&self, path: &str, answer: Value) {
        self.answers(&format!("GET {path}"), 200, answer);
    }

    /// It does not answer this before it is let go on, once.
    pub(super) fn holds(&self, asked: &str) -> Rc<Held> {
        let held = Rc::<Held>::default();
        let mut world = self.world.borrow_mut();
        world.holds.insert(asked.to_owned(), Rc::clone(&held));
        held
    }

    /// This session asks to run `ls`, once it is told or read.
    pub(super) fn asks(&self, session: &str, id: &str) -> Value {
        let call = json!({ "type": "tool", "id": "call_1", "name": "shell",
            "state": { "status": "running", "input": { "command": "ls", "workdir": "/tmp" } } });
        let message = json!({ "data": { "type": "assistant", "content": [call] } });
        self.has(&format!("/session/{session}/message/msg_asks"), message);
        json!({ "id": id, "sessionID": session, "action": "shell", "resources": ["ls"],
            "source": { "type": "tool", "messageID": "msg_asks", "id": "call_1" } })
    }

    /// These are its messages, the newest first.
    pub(super) fn says(&self, messages: Value) {
        let mut page = json!({ "cursor": {} });
        page["data"] = messages;
        self.has("/session/ses_1/message?order=desc&limit=20", page);
    }

    /// Something happens in a session.
    pub(super) fn event(&self, kind: &str, session: &str, mut data: Value) {
        data["sessionID"] = json!(session);
        self.raw(&json!({ "id": "evt_1", "type": kind, "data": data }).to_string());
    }

    pub(super) fn raw(&self, line: &str) {
        let line = format!("data: {line}\n\n");
        let mut world = self.world.borrow_mut();
        world
            .streams
            .retain(|stream| stream.send(line.clone()).is_ok());
    }

    pub(super) fn posts(&self) -> Vec<(String, Value)> {
        self.world.borrow().posts.clone()
    }

    pub(super) fn talk(&self) -> Sees {
        let (talk, heard, far) = pair();
        spawn_local(super::super::talk(
            self.service.clone(),
            ROOT.to_owned(),
            far,
        ));
        Sees {
            talk,
            heard,
            cut: Cut::default(),
            cuts: 0,
            asked: Vec::new(),
            news: Vec::new(),
        }
    }
}

async fn serve(mut stream: TcpStream, world: Rc<RefCell<World>>) {
    let Some((asked, lets_in, body)) = request(&mut stream).await else {
        return;
    };
    let key = STANDARD.encode(format!("opencode:{}", world.borrow().password));
    let answer = if lets_in != format!("Basic {key}") {
        Some((401, json!({ "message": "Authentication required" })))
    } else if asked == "GET /event" {
        let (to, events) = mpsc::unbounded_channel();
        world.borrow_mut().streams.push(to);
        stream_events(stream, events).await;
        return;
    } else {
        let held = world.borrow_mut().holds.remove(&asked);
        if let Some(held) = held {
            held.came.notify_one();
            held.goes_on.notified().await;
        }
        world.borrow_mut().answer(asked, body)
    };
    let Some((status, answer)) = answer else {
        return;
    };
    let answer = answer.to_string();
    let length = answer.len();
    let head = format!("HTTP/1.1 {status} X\r\ncontent-length: {length}\r\n\r\n");
    let _ = stream.write_all((head + &answer).as_bytes()).await;
}

async fn stream_events(mut stream: TcpStream, mut events: mpsc::UnboundedReceiver<String>) {
    let up = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n\
        data: {\"type\":\"server.connected\",\"data\":{}}\n\n";
    let mut next = Some(up.to_owned());
    while let Some(line) = next {
        if stream.write_all(line.as_bytes()).await.is_err() {
            return;
        }
        next = events.recv().await;
    }
}

/// What is asked, what lets it in, and what comes with it.
async fn request(stream: &mut TcpStream) -> Option<(String, String, Value)> {
    let mut came = Vec::new();
    loop {
        let text = String::from_utf8_lossy(&came).into_owned();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let header = |name: &str| {
                let mut lines = head.lines().filter_map(|line| line.split_once(": "));
                lines
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| value.to_owned())
            };
            let length = header("content-length").map_or(Some(0), |length| length.parse().ok())?;
            if body.len() >= length {
                let mut first = head.split(' ');
                let (method, path) = (first.next()?, first.next()?);
                let asked = format!("{method} {}", path.strip_prefix("/api")?);
                let body = serde_json::from_str(body).unwrap_or(Value::Null);
                return Some((asked, header("authorization").unwrap_or_default(), body));
            }
        }
        if stream.read_buf(&mut came).await.ok()? == 0 {
            return None;
        }
    }
}

impl World {
    fn answer(&mut self, asked: String, body: Value) -> Option<(u16, Value)> {
        let nothing = (404, json!({ "message": "nothing is there" }));
        let mut answer = self.answers.get(&asked).cloned();
        if asked == "POST /session/ses_1/prompt" && answer.is_none() {
            let id = body["id"].to_string();
            let text = self.texts.entry(id).or_insert_with(|| body["text"].clone());
            let data = json!({ "id": body["id"], "payload": { "text": text } });
            answer = Some((200, json!({ "data": data })));
        }
        if asked.starts_with("POST") {
            self.posts.push((asked, body));
            if self.cuts > 0 {
                self.cuts -= 1;
                return None;
            }
        } else {
            self.gets.push(asked);
        }
        Some(answer.unwrap_or(nothing))
    }
}

/// Somebody who talks with the agent.
pub(super) struct Sees {
    pub(super) talk: Talk,
    pub(super) heard: Heard,
    pub(super) cut: Cut,
    /// How often it began anew.
    pub(super) cuts: usize,
    pub(super) asked: Vec<Question>,
    /// One word for each of the news.
    pub(super) news: Vec<&'static str>,
}

impl Sees {
    /// Take the news until it is so.
    pub(super) async fn until(&mut self, is_so: impl Fn(&Self) -> bool) {
        while !is_so(self) {
            let next = timeout(Duration::from_secs(20), self.heard.next()).await;
            let next = next.unwrap_or_else(|_| panic!("never: {:?} {:?}", self.cut, self.asked));
            assert!(!format!("{next:?}").contains(PASSWORD));
            match next {
                None => panic!("the talk is over"),
                Some(News::Cut(cut)) => {
                    self.cut = cut;
                    self.cuts += 1;
                    self.news.push("cut");
                }
                Some(News::Changes(changes)) => {
                    for change in changes {
                        self.cut.take(change);
                    }
                    self.news.push("changes");
                }
                Some(News::Questions(asked)) => {
                    self.asked = asked;
                    self.news.push("questions");
                }
            }
        }
    }

    /// Wait until it is connected and has all.
    pub(super) async fn is_live(&mut self) {
        let cuts = self.cuts;
        self.until(|sees| sees.cuts > cuts && sees.phase() == Phase::Live)
            .await;
        self.until(|sees| sees.news.last() == Some(&"questions"))
            .await;
    }

    pub(super) const fn phase(&self) -> Phase {
        self.cut.state.phase
    }

    pub(super) fn why(&self) -> &str {
        self.cut.state.why.as_deref().unwrap_or_default()
    }

    /// The texts of all entries, one that waits in brackets.
    pub(super) fn texts(&self) -> Vec<String> {
        let entries = self.cut.entries.iter();
        let text = entries.map(|entry| {
            if entry.queued {
                format!("[{}]", entry.text)
            } else {
                entry.text.clone()
            }
        });
        text.collect()
    }
}
