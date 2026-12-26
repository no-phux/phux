//! Answers to what a block asks, with a creator that asks. The server runs in
//! this process, because the program has no such creator yet.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_config::KeepAwake;
use phux_core::block::{BlockKey, Evidence, FlavorName, FlavorRef, HostKey, Opaque, Party};
use phux_core::{OperationId, PrincipalId, SessionKey};
use phux_creator_kit::toy::Echo;
use phux_protocol::kinds::Verb;
use phux_protocol::v2::client::{AskAnswer, FromClient, Hold, ViewOpen};
use phux_protocol::v2::server::{Answered, Failed, Failure, ToClient};
use phux_protocol::v2::terminal::Signal;
use phux_protocol::v2::{BlockRef, Open, Private, Reply as Says, Verdict};
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::creator::{
    Answer, AnswerBy, AnswerVerdict, Ask, AskForm, BlockIo, BlockPort, Call, CallFailed, Creator,
    CreatorPort, Declaration, Effect, Gone, Input, InputVerdict, Local, MethodSpec, Need, OpenView,
    OutputSpec, Refused, Repeat, Reply, Resume, Review, Size, Start, StartFailed, Started, Stop,
    ViewFailed, ViewStart,
};
use phux_server::hub::SatelliteSource;
use phux_server::server2::{Config, JUDGES_WITHIN, SOCKET, serve};
use tempfile::TempDir;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use crate::client::{Client, rand_bytes, same};
use crate::life::{made, session};
use crate::server::until;

const QUESTION: &str = "word";

/// For a creator that does not say in time.
const SHORT: Duration = Duration::from_millis(100);

const KEYS: &str = "keys";

/// A method that has no result until its creator goes on.
const WAIT: &str = "wait";

/// What the creator got, and what holds back its verdict on "later".
#[derive(Debug, Default)]
struct Heard {
    answers: Mutex<Vec<Answer>>,
    goes_on: Notify,
}

impl Heard {
    fn count(&self) -> usize {
        self.answers.lock().unwrap().len()
    }
}

/// `toy.echo`, whose blocks ask for a word.
#[derive(Debug)]
struct Asker {
    echo: Echo,
    heard: Arc<Heard>,
}

fn question(revision: u64) -> Ask {
    Ask {
        id: QUESTION.parse().unwrap(),
        revision,
        title: "Which word?".to_owned(),
        body: None,
        form: AskForm::Text { multiline: false }.into(),
        open_in: None,
        answerable: true,
        answer_by: AnswerBy::Person,
        until: None,
        exact: true,
    }
}

impl Creator for Asker {
    fn declare(&self) -> Declaration {
        let mut declaration = self.echo.declare();
        for flavor in &mut declaration.flavors {
            flavor.facts.converses = true;
            // One that shows more than who only looks may see.
            let keys = OutputSpec {
                name: KEYS.parse().unwrap(),
                watch: Need::of(&[Verb::Input]),
                ..flavor.outputs[0].clone()
            };
            flavor.outputs.push(keys);
            flavor.methods.push(MethodSpec {
                name: WAIT.parse().unwrap(),
                effect: Effect::Write,
                need: Need::of(&[Verb::Input]),
                drives: false,
                args_schema: None,
                result_schema: None,
                repeat: Repeat::Once,
                timeout_ms: 100,
            });
        }
        declaration
    }

    fn registered(&self, core: CreatorPort) {
        self.echo.registered(core);
    }

    fn start(&self, start: Start, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        let started = self.echo.start(start, core.clone());
        let heard = self.heard.clone();
        Box::pin(async move {
            let mut started = started.await?;
            core.ask(question(1));
            let echo = started.io;
            started.io = Arc::new(Asks { echo, core, heard });
            Ok(started)
        })
    }

    fn review(&self, flavor: &FlavorName, saved: &Opaque) -> Result<Review, Refused> {
        self.echo.review(flavor, saved)
    }

    fn resume(&self, resume: Resume, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        self.echo.resume(resume, core)
    }

    fn call(&self, call: Call) -> Local<Result<Opaque, CallFailed>> {
        self.echo.call(call)
    }
}

#[derive(Debug)]
struct Asks {
    echo: Arc<dyn BlockIo>,
    core: BlockPort,
    heard: Arc<Heard>,
}

impl BlockIo for Asks {
    fn answer(&self, answer: Answer) -> Local<AnswerVerdict> {
        let word = match answer.reply.known() {
            Some(Reply::Text(word)) => word.clone(),
            other => panic!("that is no word: {other:?}"),
        };
        let (heard, core) = (self.heard.clone(), self.core.clone());
        heard.answers.lock().unwrap().push(answer);
        if word == "another" {
            self.core.ask(question(2));
        }
        Box::pin(async move {
            match word.as_str() {
                "later" => heard.goes_on.notified().await,
                "never" => {
                    heard.goes_on.notified().await;
                    core.ask(question(2));
                    std::future::pending::<()>().await;
                }
                "lost" => return AnswerVerdict::Unknown,
                "wrong" | "another" => {
                    let why = "not that one".to_owned();
                    return AnswerVerdict::Refused { why };
                }
                _ => {}
            }
            AnswerVerdict::Taken
        })
    }

    fn input(&self, input: Input) -> Option<InputVerdict> {
        self.echo.input(input)
    }

    fn resize(&self, size: Size) -> Result<(), Refused> {
        self.echo.resize(size)
    }

    fn call(&self, call: Call) -> Local<Result<Opaque, CallFailed>> {
        if call.method != *WAIT {
            return self.echo.call(call);
        }
        let heard = self.heard.clone();
        Box::pin(async move {
            heard.goes_on.notified().await;
            Ok(call.args)
        })
    }

    fn save(&self) -> Local<Result<Option<Opaque>, Refused>> {
        self.echo.save()
    }

    fn stop(&self, how: Stop) {
        self.echo.stop(how);
    }

    fn closed(&self, gone: Gone) {
        self.echo.closed(gone);
    }

    fn view(&self, open: OpenView) -> Local<Result<ViewStart, ViewFailed>> {
        self.echo.view(open)
    }
}

/// A server with that creator, one block of it, and who watches.
pub struct Here {
    home: TempDir,
    heard: Arc<Heard>,
    stop: CancellationToken,
    thread: Option<JoinHandle<()>>,
    pub host: HostKey,
    session: SessionKey,
    pub block: BlockKey,
}

impl Here {
    pub fn new() -> (Self, Client) {
        Self::that_waits(JUDGES_WITHIN)
    }

    /// One that waits so long for a verdict.
    fn that_waits(within: Duration) -> (Self, Client) {
        let home = tempfile::tempdir().unwrap();
        let (heard, stop) = (Arc::new(Heard::default()), CancellationToken::new());
        let (theirs, dir, stops) = (heard.clone(), home.path().join("two"), stop.clone());
        let thread = std::thread::spawn(move || {
            let echo = Echo::default();
            run(
                dir,
                Arc::new(Asker {
                    echo,
                    heard: theirs,
                }),
                stops,
                within,
            );
        });
        let socket = home.path().join("two").join(SOCKET);
        let mut client = Client::new(&socket);
        let session = session(&mut client, "work");
        let flavor = FlavorRef {
            creator: "toy.echo".parse().unwrap(),
            flavor: Echo::flavor(),
            from: None,
            base: None,
        };
        let opening = Opening::new(flavor, Echo::options("hello"));
        let open = Request::open_tab(session, None, &OpenTab::of(opening));
        let here = Self {
            home,
            heard,
            stop,
            thread: Some(thread),
            host: client.host,
            session,
            block: made(&client.done(&open)),
        };
        here.asks(&mut client, Some(1));
        (here, client)
    }

    fn joined(&self) -> Client {
        let mut client = Client::new(&self.home.path().join("two").join(SOCKET));
        client.watch(self.session);
        client
    }

    /// Wait until the question has this revision for a client, or is over.
    fn asks(&self, client: &mut Client, revision: Option<u64>) {
        client.until(&format!("the question at {revision:?}"), |client| {
            let live = client
                .mirror
                .view()
                .and_then(|view| view.live_of(self.block));
            let asked = live.and_then(|live| live.asks.first());
            asked.map(|ask| ask.revision) == revision
        });
    }

    fn message(&self, id: OperationId, revision: u64, word: &str, request_id: u32) -> FromClient {
        let answer = AskAnswer {
            request_id,
            caller: None,
            block: BlockRef {
                host: same(&self.host),
                block: same(&self.block),
            },
            ask: same(&QUESTION),
            revision,
            operation: same(&id),
            reply: Box::new(Private(Open::Known(Says::Text(word.to_owned())))),
            asked_by: None,
        };
        answer.into()
    }

    fn says(
        &self,
        client: &mut Client,
        id: OperationId,
        revision: u64,
        word: &str,
    ) -> Result<Answered, Box<Failed>> {
        match client.ask(|request| self.message(id, revision, word, request)) {
            Ok(ToClient::Answered(answered)) => {
                assert_eq!(answered.operation, Some(same(&id)));
                Ok(answered)
            }
            Ok(other) => panic!("that is no answer: {other:?}"),
            Err(failed) => Err(Box::new(failed)),
        }
    }

    fn verdict(&self, client: &mut Client, id: OperationId, revision: u64, word: &str) -> Verdict {
        self.says(client, id, revision, word).unwrap().verdict
    }

    fn end(&mut self) {
        self.stop.cancel();
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

impl Drop for Here {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

/// A 2.0 server in this thread, with one more creator.
pub fn run(dir: PathBuf, more: Arc<dyn Creator>, stop: CancellationToken, judges_within: Duration) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let config = Config {
        dir,
        name: "here".to_owned(),
        engine: Arc::new(phux_terminal::TerminalEngine),
        shell: "/bin/sh".to_owned(),
        first: phux_config::FirstSession::default(),
        notes: false,
        history: phux_config::ScrollbackLimits::default(),
        creators: vec![more],
        judges_within,
        awake: KeepAwake::Off,
        agent: false,
        linked: SatelliteSource::new(|| Ok(Vec::new())),
        ssh: "ssh".into(),
        stop,
        again: None,
    };
    let served = tokio::task::LocalSet::new().block_on(&runtime, serve(config));
    served.unwrap();
}

fn new_id() -> OperationId {
    OperationId::from_bytes(rand_bytes())
}

#[test]
fn an_answer_closes_the_question_for_everyone() {
    let (here, mut client) = Here::new();
    let mut other = here.joined();
    here.asks(&mut other, Some(1));

    let refused = here.says(&mut client, new_id(), 1, "wrong").unwrap();
    assert_eq!(refused.verdict, Verdict::Refused);
    assert_eq!(refused.why.as_deref(), Some("not that one"));

    // It asks something else now, and an answer to the first is too late.
    assert_eq!(
        here.verdict(&mut client, new_id(), 1, "another"),
        Verdict::Refused
    );
    here.asks(&mut client, Some(2));
    assert_eq!(
        here.verdict(&mut client, new_id(), 1, "old"),
        Verdict::TooLate
    );
    assert_eq!(here.heard.count(), 2, "the late one went to the creator");

    assert_eq!(
        here.verdict(&mut client, new_id(), 2, "good"),
        Verdict::Taken
    );
    here.asks(&mut client, None);
    here.asks(&mut other, None);
    assert_eq!(
        here.verdict(&mut other, new_id(), 2, "mine"),
        Verdict::TooLate
    );
    let answers = here.heard.answers.lock().unwrap().clone();
    assert_eq!(answers.len(), 3);
    let by = &answers[2].by;
    let owner = Party::Principal(PrincipalId::Owner.into());
    assert_eq!(by.party.known(), Some(&owner));
    assert_eq!(by.evidence.known(), Some(&Evidence::Issued));
}

/// An answer is typed, so only who may type gives one.
#[test]
fn whoever_has_the_keyboard_alone_answers() {
    let (here, mut client) = Here::new();
    let mut other = here.joined();
    client.lease(here.block, Hold::Take, None).unwrap();
    let no = here.says(&mut other, new_id(), 1, "good").unwrap_err();
    assert_eq!(no.code, ErrorCode::InputLeaseHeld);
    assert_eq!(no.refusal.unwrap().held_by.unwrap().id, client.id);
    assert_eq!(here.heard.count(), 0, "it went to the creator");
    here.asks(&mut other, Some(1));
    assert_eq!(
        here.verdict(&mut client, new_id(), 1, "good"),
        Verdict::Taken
    );
}

#[test]
fn the_same_answer_twice_is_given_once() {
    let (here, mut client) = Here::new();
    let id = new_id();
    client.send(here.message(id, 1, "later", 7_001));
    until("the creator has it", || {
        (here.heard.count() == 1).then_some(())
    });

    // Someone else is not heard meanwhile. Its sender, back on another
    // connection, waits for the first verdict.
    let mut other = here.joined();
    let refused = here.says(&mut other, new_id(), 1, "mine").unwrap();
    assert_eq!(refused.verdict, Verdict::Refused);
    let why = "another answer to this is on its way";
    assert_eq!(refused.why.as_deref(), Some(why));
    other.send(here.message(id, 1, "later", 7_002));
    // Heard after that one, so that one waits by now.
    other.host_view();
    here.heard.goes_on.notify_one();
    for (client, request) in [(&mut client, 7_001), (&mut other, 7_002)] {
        let answered = loop {
            if let ToClient::Answered(answered) = client.hear() {
                break answered;
            }
        };
        let was = (answered.request_id, answered.verdict);
        assert_eq!(was, (request, Verdict::Taken));
    }

    // Also when it is over, and never for another question.
    let mut again = here.joined();
    assert_eq!(here.verdict(&mut again, id, 1, "later"), Verdict::Taken);
    let failed = here.says(&mut again, id, 2, "later").unwrap_err();
    assert_eq!(failed.message, "another answer had this id");
    assert_eq!(here.heard.count(), 1);
}

#[test]
fn an_answer_nobody_can_tell_of_is_not_given_again() {
    let (here, mut client) = Here::new();
    let id = new_id();
    for _ in 0..2 {
        assert_eq!(here.verdict(&mut client, id, 1, "lost"), Verdict::Unknown);
    }
    assert_eq!(here.heard.count(), 1);
    // The question is still there, for a new answer.
    assert_eq!(
        here.verdict(&mut client, new_id(), 1, "good"),
        Verdict::Taken
    );
}

/// Its sender hears that nobody knows, and the question takes no other
/// answer until the creator asks something new.
#[test]
fn a_creator_that_never_says_holds_up_nobody() {
    let (here, mut client) = Here::that_waits(SHORT);
    let id = new_id();
    for _ in 0..2 {
        assert_eq!(here.verdict(&mut client, id, 1, "never"), Verdict::Unknown);
    }
    let refused = here.says(&mut client, new_id(), 1, "good").unwrap();
    assert_eq!(refused.verdict, Verdict::Refused);
    assert_eq!(here.heard.count(), 1);

    here.heard.goes_on.notify_one();
    here.asks(&mut client, Some(2));
    let good = here.verdict(&mut client, new_id(), 2, "good");
    assert_eq!(good, Verdict::Taken);
    here.asks(&mut client, None);
    assert_eq!(here.verdict(&mut client, id, 1, "never"), Verdict::Unknown);
    assert_eq!(here.heard.count(), 2);
}

/// A verdict that comes after all still counts for the question.
#[test]
fn a_late_verdict_closes_the_question() {
    let (here, mut client) = Here::that_waits(SHORT);
    let id = new_id();
    assert_eq!(here.verdict(&mut client, id, 1, "later"), Verdict::Unknown);
    here.asks(&mut client, Some(1));
    here.heard.goes_on.notify_one();
    here.asks(&mut client, None);
    assert_eq!(here.verdict(&mut client, id, 1, "later"), Verdict::Unknown);
    let over = here.verdict(&mut client, new_id(), 1, "good");
    assert_eq!(over, Verdict::TooLate);
    assert_eq!(here.heard.count(), 1);
}

/// No client hears it either, not even in an event.
#[test]
fn what_an_answer_says_is_kept_nowhere() {
    const SECRET: &str = "swordfish-7f3a";
    let (mut here, mut client) = Here::new();
    let mut other = here.joined();
    here.asks(&mut other, Some(1));
    client.send(here.message(new_id(), 1, SECRET, 7_001));
    for client in [&mut client, &mut other] {
        here.asks(client, None);
        let view = format!("{:?}", client.mirror.view());
        assert!(!view.contains(SECRET), "{view}");
    }
    here.end();
    let files = files_in(here.home.path());
    assert!(files.iter().any(|file| file.ends_with("v2.sqlite3")));
    for file in files {
        let bytes = std::fs::read(&file).unwrap_or_default();
        let has = |bytes: &[u8]| {
            bytes
                .windows(SECRET.len())
                .any(|at| at == SECRET.as_bytes())
        };
        assert!(!has(&bytes), "{}", file.display());
    }
}

fn files_in(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files_in(&path));
        } else {
            found.push(path);
        }
    }
    found
}

/// Whoever calls hears that nobody knows. The late result is taken and told to
/// nobody, and the block is called as before.
#[test]
fn a_method_that_never_ends_holds_up_nobody() {
    let (here, mut client) = Here::new();
    let call = |client: &mut Client| {
        // What it is called with does not matter here.
        client.signal(here.block, WAIT, Signal::Freeze, new_id(), false)
    };
    let failed = call(&mut client).unwrap_err();
    assert_eq!(failed.outcome, Some(Failure::Unknown));
    assert!(failed.operation.is_some());
    here.heard.goes_on.notify_one();
    client.host_view();
    here.heard.goes_on.notify_one();
    assert!(matches!(call(&mut client), Ok(ToClient::BlockResult(_))));
    assert_eq!(
        here.verdict(&mut client, new_id(), 1, "good"),
        Verdict::Taken
    );
}

/// A creator says what looking at each of its outputs takes.
#[test]
fn an_output_that_takes_more_than_looking_is_not_for_who_only_looks() {
    let (here, mut owner) = Here::new();
    let formats = Echo::default().declare().flavors[0].outputs[0]
        .formats
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    let open = |client: &mut Client, output: &str| {
        let block = BlockRef {
            host: same(&here.host),
            block: same(&here.block),
        };
        client.ask(|request_id| {
            let open = ViewOpen {
                request_id,
                caller: None,
                block,
                output: output.to_owned(),
                formats: formats.clone(),
                size: None,
                after_log: None,
                after_run: None,
                after: None,
                only_looks: None,
                up: None,
                answers: None,
                asked_by: None,
            };
            open.into()
        })
    };
    let mut looker = Client::that_looks(&here.home.path().join("two").join(SOCKET));
    looker.watch(here.session);
    let first = Echo::default().declare().flavors[0].outputs[0]
        .name
        .to_string();
    open(&mut looker, &first).unwrap();
    let no = open(&mut looker, KEYS).unwrap_err();
    assert_eq!(no.code, ErrorCode::PermissionDenied, "{no:?}");
    open(&mut owner, KEYS).unwrap();
}
