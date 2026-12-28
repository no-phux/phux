//! A block that shows 30 pictures a second, over lines of several kinds.

use std::collections::VecDeque;
use std::io::{Read as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_core::SessionKey;
use phux_core::block::{BlockKey, EndsWith, Facts, FlavorName, FlavorRef, Opaque, Outcome};
use phux_protocol::ids::StreamId;
use phux_protocol::kinds::Verb;
use phux_protocol::v2::client::{BlockRead, Target, ViewClose, ViewOpen, ViewShown};
use phux_protocol::v2::server::ToClient;
use phux_protocol::v2::{self as wire};
use phux_resource::creator::{
    Answer, AnswerVerdict, BlockIo, BlockPort, CONTRACT, Call, CallFailed, Creator, CreatorPort,
    Declaration, Delivery, Effect, Flavor, Gone, Input, InputVerdict, Local, MethodSpec, Need,
    NewSnapshot, OpenView, OutputSpec, Refused, Repeat, Resume, Review, Size, SizeUnit, Start,
    StartFailed, StartSummary, Started, Stop, Tag, ViewFailed, ViewStart,
};
use phux_server::server2::{JUDGES_WITHIN, SOCKET};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

use crate::client::{Client, same};
use crate::life::{command, made, session};
use crate::server::run;

const FORMAT: &str = "film.picture/1";
const PICTURE: usize = 100_000;
const APART: Duration = Duration::from_millis(33);

fn now<T: 'static>(it: T) -> Local<T> {
    Box::pin(std::future::ready(it))
}

fn tag(name: &str) -> Tag {
    Tag::new(name).unwrap()
}

/// What a film did. Its clock runs whether or not anyone looks.
#[derive(Debug)]
struct Film {
    began: Instant,
    drew: AtomicU64,
    watched: AtomicBool,
    over: AtomicBool,
    told: Mutex<Vec<bool>>,
    /// How often its clock went on, whoever looks.
    ticks: Mutex<u64>,
    ticked: Condvar,
}

impl Film {
    /// Wait until its clock went on so often.
    fn passes(&self, times: u64) {
        let mut ticks = self.ticks.lock().unwrap();
        let until = *ticks + times;
        while *ticks < until {
            ticks = self.ticked.wait(ticks).unwrap();
        }
        drop(ticks);
    }

    /// Wait until it was told that somebody looks, or that nobody does.
    fn hears(&self, watched: bool) {
        while self.told.lock().unwrap().last() != Some(&watched) {
            self.passes(1);
        }
    }

    /// The time, at the start of a picture's body.
    fn frame(&self) -> Vec<u8> {
        let ms = u64::try_from(self.began.elapsed().as_millis()).unwrap();
        let mut body = ms.to_be_bytes().to_vec();
        body.resize(PICTURE, 7);
        body
    }

    fn age(&self, body: &[u8]) -> Duration {
        let ms = u64::from_be_bytes(body[..8].try_into().unwrap());
        let made = Duration::from_millis(ms);
        self.began.elapsed().saturating_sub(made)
    }
}

/// The creator, with one film.
#[derive(Debug)]
struct Films(Arc<Film>);

#[derive(Debug)]
struct Run(Arc<Film>, BlockPort);

impl Creator for Films {
    fn declare(&self) -> Declaration {
        Declaration {
            name: "test.film".parse().unwrap(),
            version: "1".to_owned(),
            contract: CONTRACT,
            requires: std::collections::BTreeSet::new(),
            takes_flavors: false,
            flavors: vec![Flavor {
                uses_ssh_keys: false,
                knows_reader: false,
                name: "film".parse().unwrap(),
                other_names: Vec::new(),
                title: "Film".to_owned(),
                opens: true,
                open_need: Need::of(&[Verb::Create]),
                options_schema: None,
                options_format: tag("film.none/1"),
                outputs: vec![OutputSpec {
                    name: tag("picture"),
                    delivery: Delivery::Snapshot,
                    formats: vec![tag(FORMAT)],
                    watch: Need::of(&[Verb::Observe]),
                }],
                input: Vec::new(),
                input_need: Need::of(&[Verb::Input]),
                methods: vec![MethodSpec {
                    name: tag("look"),
                    effect: Effect::Read,
                    need: Need::of(&[Verb::Observe]),
                    drives: false,
                    names: None,
                    on_session: false,
                    args_schema: None,
                    result_schema: None,
                    repeat: Repeat::Safe,
                    timeout_ms: 5000,
                }],
                events: Vec::new(),
                size: SizeUnit::Pixels,
                facts: Facts {
                    ends_with: EndsWith::Itself,
                    ..Facts::UNSEEN
                },
            }],
            methods: Vec::new(),
        }
    }

    fn registered(&self, core: CreatorPort) {
        core.list_done();
    }

    fn start(&self, _: Start, port: BlockPort) -> Local<Result<Started, StartFailed>> {
        let (film, shows) = (self.0.clone(), port.clone());
        tokio::task::spawn_local(async move {
            let mut ticks = tokio::time::interval(APART);
            while !film.over.load(SeqCst) {
                ticks.tick().await;
                *film.ticks.lock().unwrap() += 1;
                film.ticked.notify_all();
                if film.watched.load(SeqCst) {
                    film.drew.fetch_add(1, SeqCst);
                    shows.snapshot("picture").unwrap().set(NewSnapshot {
                        format: tag(FORMAT),
                        size: None,
                        body: film.frame().into(),
                    });
                }
            }
        });
        now(Ok(Started {
            io: Arc::new(Run(self.0.clone(), port)),
            fast: None,
            proc: None,
        }))
    }

    fn review(
        &self,
        _: &FlavorName,
        saved: &Opaque,
        _: Option<&Opaque>,
    ) -> Result<Review, Refused> {
        Ok(Review {
            options: saved.clone(),
            summary: StartSummary::default(),
            needs_owner: false,
        })
    }

    fn resume(&self, _: Resume, _: BlockPort) -> Local<Result<Started, StartFailed>> {
        panic!("nothing carries a film")
    }

    fn call(&self, _: Call) -> Local<Result<Opaque, CallFailed>> {
        panic!("it has no methods of its own")
    }
}

impl BlockIo for Run {
    fn input(&self, _: Input) -> Option<InputVerdict> {
        None
    }

    fn resize(&self, _: Size) -> Result<(), Refused> {
        Ok(())
    }

    fn watched(&self, output: &Tag, watched: bool) {
        assert_eq!(output.as_str(), "picture");
        self.0.watched.store(watched, SeqCst);
        self.0.told.lock().unwrap().push(watched);
    }

    /// What is true now, whoever looks.
    fn call(&self, _: Call) -> Local<Result<Opaque, CallFailed>> {
        now(Ok(Opaque {
            format: FORMAT.into(),
            bytes: self.0.frame().into(),
        }))
    }

    fn answer(&self, _: Answer) -> Local<AnswerVerdict> {
        now(AnswerVerdict::TooLate)
    }

    fn save(&self) -> Local<Result<Option<Opaque>, Refused>> {
        now(Ok(None))
    }

    fn stop(&self, _: Stop) {
        self.0.over.store(true, SeqCst);
        self.1.ended(Outcome::Finished { ok: true });
    }

    fn closed(&self, gone: Gone) {
        self.stop(gone.how);
    }

    fn view(&self, _: OpenView) -> Local<Result<ViewStart, ViewFailed>> {
        now(Err(ViewFailed::NoFormat))
    }
}

/// A server with the film and 20 terminals.
struct Here {
    home: TempDir,
    stop: CancellationToken,
    thread: Option<JoinHandle<()>>,
    session: SessionKey,
    film: Arc<Film>,
    block: BlockKey,
    shells: Vec<BlockKey>,
}

impl Drop for Here {
    fn drop(&mut self) {
        self.stop.cancel();
        if let Some(thread) = self.thread.take() {
            let ended = thread.join();
            assert!(ended.is_ok() || std::thread::panicking());
        }
    }
}

impl Here {
    fn new() -> Self {
        let film = Arc::new(Film {
            began: Instant::now(),
            drew: AtomicU64::new(0),
            watched: AtomicBool::new(false),
            over: AtomicBool::new(false),
            told: Mutex::default(),
            ticks: Mutex::default(),
            ticked: Condvar::new(),
        });
        let home = tempfile::tempdir().unwrap();
        let stop = CancellationToken::new();
        let (dir, stops) = (home.path().join("two"), stop.clone());
        let films = Arc::new(Films(film.clone()));
        let thread = std::thread::spawn(move || run(dir, films, stops, JUDGES_WITHIN));
        let mut client = Client::new(&home.path().join("two").join(SOCKET));
        let session = session(&mut client, "work");
        let mut open =
            |what| made(&client.done(&Request::open_tab(session, None, &OpenTab::of(what))));
        let shells = (0..20).map(|_| open(command(&["/bin/cat"]))).collect();
        let flavor = FlavorRef {
            creator: "test.film".parse().unwrap(),
            flavor: "film".parse().unwrap(),
            from: None,
            base: None,
        };
        let none = Opaque {
            format: "film.none/1".into(),
            bytes: Vec::new().into(),
        };
        let block = open(Opening::new(flavor, none));
        Self {
            home,
            stop,
            thread: Some(thread),
            session,
            film,
            block,
            shells,
        }
    }

    fn socket(&self) -> PathBuf {
        self.home.path().join("two").join(SOCKET)
    }

    /// A client at the end of a line.
    fn joined(&self, line: Line) -> Client {
        let mut client = Client::new(&line.to(&self.socket(), self.home.path()));
        client.watch(self.session);
        client
    }

    fn at(&self, client: &Client) -> wire::BlockRef {
        wire::BlockRef {
            host: same(&client.host),
            block: same(&self.block),
        }
    }

    fn look(&self, client: &mut Client) -> StreamId {
        let block = self.at(client);
        let opened = client.ask(|request_id| {
            let open = ViewOpen {
                request_id,
                caller: None,
                block,
                output: String::new(),
                formats: vec![FORMAT.to_owned()],
                size: None,
                after_log: None,
                after_run: None,
                after: None,
                only_looks: None,
                up: None,
                answers: Some(true),
                scale: None,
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

    /// Show what comes for so long, and say how old each picture was.
    fn plays(&self, client: &mut Client, lasts: Duration) -> Vec<Duration> {
        let end = Instant::now() + lasts;
        let mut ages = Vec::new();
        while Instant::now() < end {
            client.hear();
            ages.extend(self.shows(client));
        }
        ages
    }

    /// Say of a picture that came that it was shown.
    fn shows(&self, client: &mut Client) -> Option<Duration> {
        let newest = client.newest.pop_front()?;
        let stream = newest.stream;
        let cut = client.views[&stream].cuts;
        client.send(ViewShown { stream, cut });
        Some(self.film.age(&newest.body))
    }

    /// How long a key takes there and back, each time for so many.
    fn keys(&self, client: &mut Client, shell: StreamId, times: std::ops::Range<u32>) -> Duration {
        let mut took = Vec::new();
        for n in times {
            let key = format!("key {n}.\n");
            let began = Instant::now();
            client.type_in(shell, &key);
            while !client.views[&shell].text().contains(key.trim()) {
                client.hear();
                self.shows(client);
            }
            took.push(began.elapsed());
        }
        middle(&mut took)
    }
}

pub fn middle(all: &mut [Duration]) -> Duration {
    all.sort();
    all[all.len() / 2]
}

/// What lies between a client and the server. It takes everything at once, as
/// ssh and a kernel do, and hands on so much a second.
#[derive(Clone, Copy)]
pub struct Line {
    pub one_way: Duration,
    pub per_second: f64,
}

pub const HERE: Line = Line {
    one_way: Duration::ZERO,
    per_second: f64::INFINITY,
};

impl Line {
    /// The socket at its near end, for one client.
    pub fn to(self, server: &Path, home: &Path) -> PathBuf {
        let near = home.join(format!("{}-{}", self.one_way.as_millis(), self.per_second));
        let listens = UnixListener::bind(&near).unwrap();
        let server = server.to_owned();
        std::thread::spawn(move || {
            let (client, _) = listens.accept().unwrap();
            let server = UnixStream::connect(server).unwrap();
            self.carries(client.try_clone().unwrap(), server.try_clone().unwrap());
            self.carries(server, client);
        });
        near
    }

    fn carries(self, mut from: UnixStream, mut to: UnixStream) {
        let (send, recv) = mpsc::channel::<(Instant, Vec<u8>)>();
        std::thread::spawn(move || {
            let mut some = [0; 16 * 1024];
            while let Ok(n @ 1..) = from.read(&mut some) {
                drop(send.send((Instant::now() + self.one_way, some[..n].to_vec())));
            }
        });
        std::thread::spawn(move || {
            let mut free = Instant::now();
            let mut waiting = VecDeque::new();
            loop {
                let wait = waiting.front().map(|(at, _): &(Instant, Vec<u8>)| {
                    at.saturating_duration_since(Instant::now())
                });
                let came = match wait {
                    Some(Duration::ZERO) => Err(RecvTimeoutError::Timeout),
                    Some(wait) => recv.recv_timeout(wait),
                    None => recv.recv().map_err(RecvTimeoutError::from),
                };
                match came {
                    Ok((due, bytes)) => {
                        let long = f64::from(u32::try_from(bytes.len()).unwrap()) / self.per_second;
                        free = free.max(due) + Duration::from_secs_f64(long);
                        waiting.push_back((free, bytes));
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        let (_, bytes) = waiting.pop_front().unwrap();
                        if to.write_all(&bytes).is_err() {
                            return;
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            for (_, bytes) in waiting {
                drop(to.write_all(&bytes));
            }
            drop(to.shutdown(std::net::Shutdown::Write));
        });
    }
}

/// How many come, how old they are, and what a key waits for. A line that is
/// slow or long keeps nothing from the client that sits beside the server.
#[test]
fn a_moving_picture_is_as_new_as_its_line_allows() {
    let here = Here::new();
    let lasts = Duration::from_secs(4);
    std::thread::scope(|scope| {
        let here = &here;
        let one = |shell: usize, line: Line| {
            scope.spawn(move || {
                let mut client = here.joined(line);
                let shell = client.open_view(here.shells[shell], Some((80, 24)));
                let alone = here.keys(&mut client, shell, 0..5);
                here.look(&mut client);
                // Until it has found out what the line is like.
                here.plays(&mut client, Duration::from_secs(2));
                let mut ages = here.plays(&mut client, lasts);
                let key = here.keys(&mut client, shell, 5..14);
                (ages.len(), middle(&mut ages), key.saturating_sub(alone))
            })
        };
        let near = one(0, HERE);
        let slow = one(
            1,
            Line {
                one_way: Duration::ZERO,
                per_second: 1e6,
            },
        );
        let long = one(
            2,
            Line {
                one_way: Duration::from_millis(75),
                per_second: 50e6,
            },
        );
        let [near, slow, long] = [near, slow, long].map(|one| one.join().unwrap());
        let ms = Duration::from_millis;
        // Far from what a quiet machine shows, near what a line that lags or that
        // holds up another would.
        assert!(
            near.0 >= 60 && near.1 < ms(200) && near.2 < ms(150),
            "{near:?}"
        );
        // Ten a second fit. A key waits for the two that are on their way.
        assert!((20..=42).contains(&slow.0), "{slow:?}");
        assert!(slow.1 < ms(600) && slow.2 < ms(500), "{slow:?}");
        assert!(
            long.0 >= 60 && long.1 < ms(300) && long.2 < ms(150),
            "{long:?}"
        );
    });
}

/// Nobody looks, so nothing is drawn and nothing is sent. Who reads without a
/// view is told what is true then.
#[test]
fn nothing_is_drawn_for_nobody() {
    let here = Here::new();
    let mut client = here.joined(HERE);
    let second = Duration::from_secs(1);
    here.film.passes(8);
    assert_eq!(here.film.drew.load(SeqCst), 0);
    let stream = here.look(&mut client);
    assert!(here.plays(&mut client, second).len() > 10);
    client.send(ViewClose { stream });
    client.until("the end", |client| client.views[&stream].end.is_some());
    here.film.hears(false);
    let (drew, read) = (here.film.drew.load(SeqCst), client.read);
    here.film.passes(30);
    assert_eq!(here.film.drew.load(SeqCst), drew);

    let block = here.at(&client);
    let looked = client.ask(|request_id| {
        let read = BlockRead {
            request_id,
            caller: None,
            to: Box::new(Target::Block(block)),
            method: "look".to_owned(),
            args: wire::Opaque::new("film.none/1", Vec::new()),
            asked_by: None,
        };
        read.into()
    });
    let Ok(ToClient::BlockResult(looked)) = looked else {
        panic!("that is no answer: {looked:?}");
    };
    let picture = &looked.result.bytes;
    assert!(here.film.age(picture) < second / 2);
    // That answer is all that came meanwhile.
    assert!(client.read - read < PICTURE + 2000);

    // It goes on for the next who looks.
    here.look(&mut client);
    let ages = here.plays(&mut client, second);
    assert!(ages.len() > 10, "{ages:?}");
    assert_eq!(*here.film.told.lock().unwrap(), [false, true, false, true]);
}
