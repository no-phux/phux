//! A Lua runtime on its own thread, for a client.
//!
//! A client's interface must never wait on Lua: an action can run a command
//! for seconds or wait for the person to answer a prompt. The client sends
//! [`Job`]s to the worker and reads [`Request`]s back on its own loop. A
//! request that needs the client, such as focusing a pane or asking a
//! question, carries a reply channel the worker waits on, so the client
//! must answer every one, even with an error.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use serde_json::Value;

use crate::client::{ClientOp, from_action, from_method};
use crate::host::{
    Answer, ApiError, Args, EventSink, Host, Level, Listen, Prompt, PromptText, Scope,
};
use crate::keys::{Chord, KeySpec};
use crate::runtime::{ActionInfo, BindingInfo, Diagnostic, Kind, Mode, Options, Runtime, Target};

/// Work for the Lua thread.
#[derive(Debug)]
pub enum Job {
    /// Load (or reload) the configuration file, replacing what was loaded
    /// unless an error stops it.
    Load(PathBuf),
    /// Run an action.
    Action {
        /// The action's name.
        name: String,
        /// Its arguments.
        args: Args,
        /// Where it applies.
        scope: Scope,
    },
    /// Call the function bindings of a key.
    Press {
        /// The key the client matched, as [`KeySpec`] prints it.
        key: String,
        /// Where it applies.
        scope: Scope,
        /// The keys pressed before it, for a sequence.
        prefix: Vec<String>,
    },
}

/// What a configuration file declared, for the client's keymap and palette.
#[derive(Debug, Clone, Default)]
pub struct Loaded {
    /// The file.
    pub path: PathBuf,
    /// Its actions.
    pub actions: Vec<ActionInfo>,
    /// Its bindings, oldest first; the newest for a key wins.
    pub bindings: Vec<BindingInfo>,
    /// Keys it took away from the client's defaults.
    pub unbound: Vec<KeySpec>,
    /// Its modes.
    pub modes: Vec<Mode>,
    /// What `rex.set` set.
    pub settings: Args,
    /// Problems reported before the fatal `error`, with their source lines.
    pub diagnostics: Vec<Diagnostic>,
    /// The error that stopped the file, if one did.
    pub error: Option<String>,
}

/// Something the client must do or know.
#[derive(Debug)]
pub enum Request {
    /// A file finished loading.
    Loaded(Box<Loaded>),
    /// Perform an op and send the result back.
    Client {
        /// The op.
        op: ClientOp,
        /// The work it is for.
        scope: Scope,
        /// Where the result goes. The worker waits for it.
        reply: Sender<Result<Value, ApiError>>,
    },
    /// Ask the person and send the answer back.
    Prompt {
        /// The question.
        prompt: Prompt,
        /// The work it is for.
        scope: Scope,
        /// Where the answer goes. The worker waits for it.
        reply: Sender<Answer>,
    },
    /// A log line for the client's log or status line.
    Log(Level, String),
    /// An action or key finished. An error is worth showing.
    Done {
        /// The action's name, or `key` for a function binding.
        name: String,
        /// Its result, or its error.
        result: Result<Value, String>,
    },
}

/// Builds the server host on the Lua thread.
pub type Connect = Box<dyn FnOnce() -> Result<Rc<dyn Host>, ApiError> + Send>;

/// A Lua thread a client drives.
#[derive(Debug)]
pub struct Worker {
    jobs: Sender<Job>,
    requests: Receiver<Request>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    /// Starts the thread. `connect` runs on it to reach the server; `wake`
    /// is called after every request is queued, so the client's loop can
    /// look at [`Worker::try_recv`].
    #[must_use]
    pub fn spawn(connect: Connect, wake: Box<dyn Fn() + Send>) -> Self {
        let (jobs, job_rx) = mpsc::channel();
        let (req_tx, requests) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("phux-lua".to_owned())
            .spawn(move || run(connect, &job_rx, Outbox { tx: req_tx, wake }))
            .ok();
        Self {
            jobs,
            requests,
            thread,
        }
    }

    /// Queues work. Returns `false` when the thread is gone.
    #[must_use]
    pub fn send(&self, job: Job) -> bool {
        self.jobs.send(job).is_ok()
    }

    /// The next request, without waiting.
    #[must_use]
    pub fn try_recv(&self) -> Option<Request> {
        self.requests.try_recv().ok()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Closing the job channel ends the thread's loop once the job it is
        // running returns; a client exiting doesn't wait for that.
        let _ = self.thread.take();
    }
}

struct Outbox {
    tx: Sender<Request>,
    wake: Box<dyn Fn() + Send>,
}

impl Outbox {
    fn send(&self, request: Request) -> bool {
        let sent = self.tx.send(request).is_ok();
        (self.wake)();
        sent
    }
}

/// The host a client's runtime sees: the server, plus the client through
/// the outbox.
struct ClientHost {
    server: Rc<dyn Host>,
    outbox: Rc<Outbox>,
}

impl ClientHost {
    /// Types `chord` into the pane the work is for, encoded as a terminal
    /// encodes it.
    fn send_key(&self, chord: &Chord, scope: &Scope) -> Result<Value, ApiError> {
        let block = scope
            .block_id
            .clone()
            .ok_or_else(|| ApiError::bad_request("pane.send_key: no pane is focused"))?;
        let data = crate::keys::encode(chord)
            .ok_or_else(|| ApiError::unsupported(&format!("typing {chord}")))?;
        let mut args = Args::new();
        if let Some(session) = &scope.session_id {
            args.insert("session_id".into(), Value::String(session.clone()));
        }
        args.insert("block_id".into(), Value::String(block));
        args.insert("data".into(), Value::String(data));
        self.server.call("com.superlogical.terminal.write", args)?;
        Ok(Value::Null)
    }

    fn rename_pane(&self, scope: &Scope) -> Result<Value, ApiError> {
        let block = scope
            .block_id
            .as_ref()
            .ok_or_else(|| ApiError::bad_request("pane.rename: no pane is focused"))?;
        let mut args = Args::new();
        if let Some(session) = &scope.session_id {
            args.insert("session_id".into(), session.clone().into());
        }
        args.insert("block_id".into(), block.clone().into());
        let view = self.server.call("session.describe_block", args.clone())?;
        let prompt = Prompt::Input(PromptText {
            title: "Rename pane".into(),
            placeholder: None,
            value: view
                .pointer("/block/label")
                .and_then(Value::as_str)
                .map(str::to_owned),
            confirm: None,
            timeout: 3600.0,
        });
        let Answer::Text(label) = self.prompt(&prompt, scope) else {
            return Ok(Value::Null);
        };
        args.insert("label".into(), label.into());
        self.server.call("session.set_block_label", args)
    }

    fn ask_client(&self, op: ClientOp, scope: &Scope) -> Result<Value, ApiError> {
        let (reply, answer) = mpsc::channel();
        if !self.outbox.send(Request::Client {
            op,
            scope: scope.clone(),
            reply,
        }) {
            return Err(ApiError::no_client("this"));
        }
        answer
            .recv()
            .unwrap_or_else(|_| Err(ApiError::no_client("this")))
    }
}

impl Host for ClientHost {
    fn call(&self, method: &str, args: Args) -> Result<Value, ApiError> {
        let mut scope = Scope::new(crate::host::Origin::Api);
        scope.session_id = args
            .get("session_id")
            .and_then(Value::as_str)
            .map(str::to_owned);
        if let Some(op) = from_method(method, &args) {
            return self.ask_client(op, &scope);
        }
        let requested_focus = args.get("focus").and_then(Value::as_bool);
        let focus = match method {
            "session.new_window" => requested_focus.unwrap_or(true),
            "session.new_split" => requested_focus.unwrap_or(false),
            _ => false,
        };
        let result = self.server.call(method, args)?;
        if focus && let Some(block) = result.pointer("/block_ids/0").and_then(Value::as_str) {
            // The server commits the layout. Only the caller's client takes focus.
            let _ = self.ask_client(ClientOp::FocusBlock(block.to_owned()), &scope);
        }
        Ok(result)
    }

    fn perform(&self, action: &str, args: Args, scope: &Scope) -> Result<Value, ApiError> {
        match from_action(action, &args) {
            ClientOp::SendKey(chord) => self.send_key(&chord, scope),
            ClientOp::RenamePane => self.rename_pane(scope),
            ClientOp::OpenUrl(url) => open_url(&url),
            op => self.ask_client(op, scope),
        }
    }

    fn prompt(&self, prompt: &Prompt, scope: &Scope) -> Answer {
        let (reply, answer) = mpsc::channel();
        if !self.outbox.send(Request::Prompt {
            prompt: prompt.clone(),
            scope: scope.clone(),
            reply,
        }) {
            return Answer::none("no_client");
        }
        let (Prompt::Input(text) | Prompt::Pick { text, .. }) = prompt;
        let wait = Duration::try_from_secs_f64(text.timeout).unwrap_or(Duration::from_secs(3600));
        match answer.recv_timeout(wait) {
            Ok(answer) => answer,
            Err(mpsc::RecvTimeoutError::Timeout) => Answer::none("timeout"),
            Err(mpsc::RecvTimeoutError::Disconnected) => Answer::none("cancelled"),
        }
    }

    fn listen(&self, listen: &Listen, events: EventSink) -> Result<(), ApiError> {
        self.server.listen(listen, events)
    }

    fn servers(&self) -> Vec<String> {
        self.server.servers()
    }

    fn server(&self, label: &str) -> Option<Rc<dyn Host>> {
        self.server.server(label)
    }

    fn log(&self, level: Level, message: &str) {
        self.outbox.send(Request::Log(level, message.to_owned()));
    }
}

/// A host for when the server can't be reached: calls fail, the client
/// still works.
struct Offline(ApiError);

impl Host for Offline {
    fn call(&self, _method: &str, _args: Args) -> Result<Value, ApiError> {
        Err(self.0.clone())
    }

    fn log(&self, _level: Level, _message: &str) {}
}

fn run(connect: Connect, jobs: &Receiver<Job>, outbox: Outbox) {
    let outbox = Rc::new(outbox);
    let server: Rc<dyn Host> = match connect() {
        Ok(host) => host,
        Err(e) => {
            outbox.send(Request::Log(Level::Error, e.to_string()));
            Rc::new(Offline(e))
        }
    };
    let host: Rc<dyn Host> = Rc::new(ClientHost {
        server,
        outbox: Rc::clone(&outbox),
    });
    let mut runtime: Option<Runtime> = None;
    while let Ok(job) = jobs.recv() {
        match job {
            Job::Load(path) => {
                let options = Options {
                    load_budget: Some(LOAD_BUDGET),
                    ..Options::default()
                };
                #[cfg(feature = "phux")]
                let options = options.with_rex_bin();
                let (loaded, fresh) = load(&host, &path, options);
                // What a client keeps of the last good file must still run.
                if loaded.error.is_none() || runtime.is_none() {
                    runtime = fresh;
                }
                outbox.send(Request::Loaded(Box::new(loaded)));
            }
            Job::Action { name, args, scope } => {
                // A key bound to one of Rex's own actions (`pane.split`) is the
                // client's to perform; the file's actions run here.
                let result = match runtime.as_ref() {
                    Some(rt) if rt.has_action(&name) => rt
                        .run_action(&name, args, &scope)
                        .map_err(|e| e.to_string()),
                    _ => host.perform(&name, args, &scope).map_err(|e| e.to_string()),
                };
                outbox.send(Request::Done { name, result });
            }
            Job::Press { key, scope, prefix } => {
                let result = runtime.as_ref().map_or(Ok(Value::Bool(false)), |rt| {
                    rt.press_matching(
                        |b| matches!(b.target, Target::Function(_)) && b.key.to_string() == key,
                        &scope,
                        &prefix,
                    )
                    .map(Value::Bool)
                    .map_err(|e| e.to_string())
                });
                outbox.send(Request::Done {
                    name: "key".to_owned(),
                    result,
                });
            }
        }
    }
}

/// A host for only reading a file: nothing reaches a server, and log lines
/// become diagnostics.
struct Inspecting;

impl Host for Inspecting {
    fn call(&self, method: &str, _args: Args) -> Result<Value, ApiError> {
        Err(ApiError::new(
            "no_server",
            format!("{method}: no server while only reading the file"),
        ))
    }

    fn log(&self, _level: Level, _message: &str) {}
}

/// What `path` declares, read without a server or a client: for a keymap,
/// a palette, or `phux lua check`. Calls the file makes while loading fail
/// softly, as they do in Rex before a server answers.
#[must_use]
pub fn inspect(path: &Path) -> Loaded {
    inspect_for_report(path, false)
}

/// Like [`inspect`], optionally reserving stdout for a machine-readable report.
#[must_use]
pub fn inspect_for_report(path: &Path, reserve_stdout: bool) -> Loaded {
    let options = Options {
        load_budget: Some(INSPECT_BUDGET),
        reserve_stdout,
        ..Options::default()
    };
    load(&(Rc::new(Inspecting) as Rc<dyn Host>), path, options).0
}

/// How long [`inspect`] lets a file run: a client reads the keymap on its
/// own thread, which a slow file must not hold.
const INSPECT_BUDGET: Duration = Duration::from_secs(3);

/// How long the worker lets a file load before it gives up on it, so a
/// file that never finishes cannot hold every later key.
const LOAD_BUDGET: Duration = Duration::from_secs(30);

fn load(host: &Rc<dyn Host>, path: &Path, options: Options) -> (Loaded, Option<Runtime>) {
    let mut loaded = Loaded {
        path: path.to_path_buf(),
        ..Loaded::default()
    };
    let runtime = match Runtime::new(Kind::Config, Rc::clone(host), options) {
        Ok(rt) => rt,
        Err(e) => {
            loaded.error = Some(e.to_string());
            return (loaded, None);
        }
    };
    loaded.error = runtime.load_file(path).err().map(|e| e.to_string());
    loaded.actions = runtime.actions();
    loaded.bindings = runtime.bindings();
    loaded.unbound = runtime.unbound();
    loaded.modes = runtime.modes();
    loaded.settings = runtime.settings();
    loaded.diagnostics = runtime.diagnostics();
    // Runtime::report also records the fatal error as the final diagnostic.
    // Clients already display it through `error`; keep all earlier reports.
    if let Some(error) = &loaded.error {
        let _ = loaded.diagnostics.pop_if(|last| last.message == *error);
    }
    // The terminal resolver accepts a narrower set of mode names than Rex.
    // Report each mode once, at its declaration or first binding.
    #[cfg(feature = "phux")]
    for mode in &loaded.modes {
        if !phux_config::keybind::is_valid_mode_name(&mode.name) {
            loaded.diagnostics.push(Diagnostic {
                level: Level::Error,
                source: mode.source.clone(),
                message: phux_config::keybind::KeybindError::BadModeName(mode.name.clone())
                    .to_string(),
            });
        }
    }
    (loaded, Some(runtime))
}

/// Whether the opener reads `url` as an address, and neither as an option of
/// its own nor as a file.
fn has_scheme(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|first: char| first.is_ascii_alphabetic())
            && scheme
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte))
    })
}

/// Opens `url` with the system's opener, on the machine the client runs on.
fn open_url(url: &str) -> Result<Value, ApiError> {
    if !has_scheme(url) {
        let why = "url has to be an address with a scheme, such as https://phux.dev";
        return Err(ApiError::new("bad_request", why));
    }
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| ApiError::new("failed", format!("{opener} {url}: {e}")))?;
    Ok(Value::Null)
}

#[test]
fn connection_error_leaves_the_label_to_the_client() -> Result<(), mpsc::RecvTimeoutError> {
    let connect = Box::new(|| Err(ApiError::new("no_server", "offline")));
    let worker = Worker::spawn(connect, Box::new(|| {}));
    let Request::Log(level, message) = worker.requests.recv_timeout(Duration::from_secs(5))? else {
        panic!("expected a connection error");
    };
    assert_eq!(level, Level::Error);
    assert_eq!(message, "offline (code=no_server)");
    Ok(())
}

#[test]
fn only_an_address_with_a_scheme_is_opened() {
    for url in [
        "https://a.b",
        "mailto:me@a.b",
        "x-apple.systempreferences:com",
    ] {
        assert!(has_scheme(url), "{url}");
    }
    for url in [
        "",
        "-a",
        "--help",
        "-aTerminal:x",
        ":x",
        "a.b/c:d",
        "/etc/passwd",
        "1a:b",
        " https://a.b",
    ] {
        let refused = open_url(url).expect_err(url);
        assert_eq!(refused.code, "bad_request", "{url}");
    }
}
