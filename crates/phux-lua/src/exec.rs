//! `rex.exec` and `rex.exec.start`: commands run from an argv, never a shell.
//!
//! A command lasts as long as the work that started it: when an action,
//! handler, timer, or a script's top level returns, the commands it started
//! get `SIGTERM`, unless they were started with `detach = true`.

use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mlua::{
    Function, Lua, MultiValue, RegistryKey, Table, UserData, UserDataMethods, Value as LuaValue,
};

use crate::runtime::{Inbox, State};

mod options;
mod signals;

use options::{SinkSpec, argv_list, options};
use signals::{exit_parts, signal_pid};

/// How long a finished command's output readers get to reach the end of
/// its output.
const READER_GRACE: Duration = Duration::from_millis(500);

/// The commands one piece of work started.
#[derive(Debug, Default)]
pub(crate) struct Children(Vec<Rc<Proc>>);

impl Children {
    pub(crate) fn add(&mut self, proc: Rc<Proc>) {
        self.0.push(proc);
    }

    /// Sends `SIGTERM` to every command still running that wasn't detached.
    pub(crate) fn stop_all(&mut self) {
        for proc in self.0.drain(..) {
            if !proc.detach && proc.running() {
                proc.signal("SIGTERM");
            }
        }
    }
}

/// Captured output, or a callback that receives it.
#[derive(Debug)]
enum Sink {
    Capture(Arc<Mutex<Vec<u8>>>),
    Callback(RegistryKey),
    Discard,
}

/// A running or finished command.
#[derive(Debug)]
pub(crate) struct Proc {
    id: u64,
    pid: u32,
    detach: bool,
    child: RefCell<Child>,
    stdin: RefCell<Option<ChildStdin>>,
    stdout: Sink,
    stderr: Sink,
    readers: RefCell<Vec<JoinHandle<()>>>,
    status: Cell<Option<ExitStatus>>,
    timeout: Option<Duration>,
    started: Instant,
    timed_out: Cell<bool>,
}

impl Proc {
    fn running(&self) -> bool {
        if self.status.get().is_some() {
            return false;
        }
        match self.child.borrow_mut().try_wait() {
            Ok(Some(status)) => {
                self.status.set(Some(status));
                false
            }
            Ok(None) => true,
            Err(_) => false,
        }
    }

    fn signal(&self, name: &str) -> bool {
        signal_pid(self.pid, name)
    }

    /// Waits for the command, enforcing its timeout; `limit` bounds this
    /// wait only. Returns `None` when `limit` passed first.
    fn wait(&self, lua: &Lua, state: &State, limit: Option<Duration>) -> Option<ExitStatus> {
        let start = Instant::now();
        let mut term_sent: Option<Instant> = None;
        loop {
            deliver_pending(lua, state);
            if !self.running() {
                self.join_readers();
                deliver_pending(lua, state);
                return self.status.get();
            }
            let over_budget = state.deadline.get().is_some_and(|d| Instant::now() >= d);
            if over_budget || self.timeout.is_some_and(|t| self.started.elapsed() >= t) {
                match term_sent {
                    None => {
                        self.timed_out.set(true);
                        self.signal("SIGTERM");
                        term_sent = Some(Instant::now());
                    }
                    Some(at) if at.elapsed() >= Duration::from_secs(2) => {
                        let _ = self.child.borrow_mut().kill();
                    }
                    Some(_) => {}
                }
            }
            if limit.is_some_and(|limit| start.elapsed() >= limit) {
                return None;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Waits for the output readers, but not for a background process the
    /// command left holding its pipes: after a short grace the readers are
    /// left to finish on their own.
    fn join_readers(&self) {
        let deadline = Instant::now() + READER_GRACE;
        let mut readers = self.readers.borrow_mut();
        while readers.iter().any(|r| !r.is_finished()) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        for reader in readers.drain(..) {
            if reader.is_finished() {
                let _ = reader.join();
            }
        }
    }

    fn result(&self, lua: &Lua, status: ExitStatus) -> mlua::Result<Table> {
        let out = lua.create_table()?;
        let (code, signal) = exit_parts(status);
        out.set("code", code)?;
        if let Some(signal) = signal {
            out.set("signal", signal)?;
        }
        out.set("stdout", lua.create_string(captured(&self.stdout))?)?;
        out.set("stderr", lua.create_string(captured(&self.stderr))?)?;
        let timed_out = self.timed_out.get();
        if timed_out {
            out.set("timed_out", true)?;
        }
        out.set("ok", code == 0 && !timed_out)?;
        Ok(out)
    }
}

fn captured(sink: &Sink) -> Vec<u8> {
    match sink {
        Sink::Capture(buffer) => buffer.lock().map_or_default(|b| b.clone()),
        Sink::Callback(_) | Sink::Discard => Vec::new(),
    }
}

/// Delivers output that arrived for `exec.start` callbacks.
pub(crate) fn deliver_pending(lua: &Lua, state: &State) {
    while let Ok(message) = state.inbox.try_recv() {
        match message {
            Inbox::Output {
                handle,
                stderr,
                chunk,
            } => deliver(lua, state, handle, stderr, &chunk),
            Inbox::Event(event) => state.pending.borrow_mut().push_back(event),
        }
    }
}

/// Calls the callback of handle `handle` with a piece of its output.
pub(crate) fn deliver(lua: &Lua, state: &State, handle: u64, stderr: bool, chunk: &[u8]) {
    let func = {
        let procs = state.procs.borrow();
        procs.iter().find(|p| p.id == handle).and_then(|p| {
            let sink = if stderr { &p.stderr } else { &p.stdout };
            match sink {
                Sink::Callback(key) => lua.registry_value::<Function>(key).ok(),
                Sink::Capture(_) | Sink::Discard => None,
            }
        })
    };
    let Some(func) = func else { return };
    let Ok(text) = lua.create_string(chunk) else {
        return;
    };
    state.meter.enter();
    let result = func.call::<()>(text);
    state.meter.leave();
    if let Err(e) = result {
        state
            .host
            .log(crate::host::Level::Error, &state.describe(&e));
    }
}

/// The handle `rex.exec.start` returns.
#[derive(Debug)]
struct Handle {
    proc: Rc<Proc>,
    state: Rc<State>,
}

impl UserData for Handle {
    fn add_fields<F: mlua::UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("pid", |_, this| Ok(this.proc.pid));
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("wait", |lua, this, seconds: Option<f64>| {
            let limit = seconds.map(crate::api::seconds).transpose()?;
            match this.proc.wait(lua, &this.state, limit) {
                Some(status) => Ok((LuaValue::Table(this.proc.result(lua, status)?), None)),
                None => Ok((LuaValue::Nil, Some("timeout"))),
            }
        });
        methods.add_method("write", |_, this, data: mlua::LuaString| {
            let mut stdin = this.proc.stdin.borrow_mut();
            let Some(pipe) = stdin.as_mut() else {
                return Ok((None, Some("stdin is closed".to_owned())));
            };
            match pipe.write_all(&data.as_bytes()).and_then(|()| pipe.flush()) {
                Ok(()) => Ok((Some(true), None)),
                Err(e) => Ok((None, Some(e.to_string()))),
            }
        });
        methods.add_method("close_stdin", |_, this, ()| {
            this.proc.stdin.borrow_mut().take();
            Ok(())
        });
        methods.add_method("kill", |_, this, signal: Option<LuaValue>| {
            let name = match signal {
                Some(LuaValue::String(s)) => s.to_string_lossy(),
                Some(LuaValue::Integer(n)) => n.to_string(),
                #[allow(clippy::cast_possible_truncation)]
                Some(LuaValue::Number(n)) => (n as i64).to_string(),
                _ => "SIGTERM".to_owned(),
            };
            Ok(this.proc.signal(&name))
        });
        methods.add_method("running", |_, this, ()| Ok(this.proc.running()));
    }
}

/// Installs `rex.exec`, a callable table with `start`.
pub(crate) fn install(lua: &Lua, rex: &Table, state: &Rc<State>) -> mlua::Result<()> {
    let exec = lua.create_table()?;
    let meta = lua.create_table()?;
    let st = Rc::clone(state);
    meta.set(
        "__call",
        lua.create_function(
            move |lua, (_, argv, opts): (LuaValue, LuaValue, Option<Table>)| {
                run(lua, &st, &argv, opts.as_ref())
            },
        )?,
    )?;
    exec.set_metatable(Some(meta))?;
    let st = Rc::clone(state);
    exec.set(
        "start",
        lua.create_function(move |lua, (argv, opts): (LuaValue, Option<Table>)| {
            start_lua(lua, &st, &argv, opts.as_ref())
        })?,
    )?;
    rex.set("exec", exec)?;
    Ok(())
}

fn run(
    lua: &Lua,
    state: &Rc<State>,
    argv: &LuaValue,
    opts: Option<&Table>,
) -> mlua::Result<MultiValue> {
    let proc = match spawn(lua, state, argv, opts, false) {
        Ok(proc) => proc,
        Err(message) => return fail(lua, &message),
    };
    let status = proc.wait(lua, state, None);
    let Some(status) = status else {
        return fail(lua, "the command could not be waited for");
    };
    Ok(MultiValue::from_vec(vec![LuaValue::Table(
        proc.result(lua, status)?,
    )]))
}

fn start_lua(
    lua: &Lua,
    state: &Rc<State>,
    argv: &LuaValue,
    opts: Option<&Table>,
) -> mlua::Result<MultiValue> {
    match spawn(lua, state, argv, opts, true) {
        Ok(proc) => {
            let handle = lua.create_userdata(Handle {
                proc,
                state: Rc::clone(state),
            })?;
            Ok(MultiValue::from_vec(vec![LuaValue::UserData(handle)]))
        }
        Err(message) => fail(lua, &message),
    }
}

fn fail(lua: &Lua, message: &str) -> mlua::Result<MultiValue> {
    Ok(MultiValue::from_vec(vec![
        LuaValue::Nil,
        LuaValue::String(lua.create_string(message)?),
    ]))
}

fn spawn(
    lua: &Lua,
    state: &Rc<State>,
    argv: &LuaValue,
    opts: Option<&Table>,
    start: bool,
) -> Result<Rc<Proc>, String> {
    let argv = argv_list(argv).map_err(|e| crate::runtime::lua_message(&e))?;
    state.caps.check_exec(&argv[0]).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..]);
    let opts =
        options(lua, state, opts, start, &mut cmd).map_err(|e| crate::runtime::lua_message(&e))?;
    if let Some(dir) = &state.options.rex_bin {
        cmd.env(crate::shim::REX_BIN_DIR, dir);
    }
    cmd.stdin(if opts.stdin.is_some() || opts.keep_stdin {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    cmd.stdout(stdio(&opts.stdout));
    cmd.stderr(stdio(&opts.stderr));
    #[cfg(unix)]
    if opts.detach {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", argv[0]))?;
    let id = state.next_id();
    let mut stdin = child.stdin.take();
    let mut readers = Vec::new();
    let stdout = sink(
        lua,
        opts.stdout,
        child.stdout.take(),
        id,
        false,
        &state.inbox_tx,
        &mut readers,
    )?;
    let stderr = sink(
        lua,
        opts.stderr,
        child.stderr.take(),
        id,
        true,
        &state.inbox_tx,
        &mut readers,
    )?;
    // Write stdin only once the readers drain the child's output, and off
    // this thread unless the script keeps the pipe: a child that answers
    // before it has read everything would otherwise block both sides.
    match (opts.stdin, stdin.take()) {
        (Some(data), Some(mut pipe)) if opts.keep_stdin => {
            let _ = pipe.write_all(&data);
            stdin = Some(pipe);
        }
        (Some(data), Some(mut pipe)) => {
            std::thread::spawn(move || {
                let _ = pipe.write_all(&data);
            });
        }
        (None, pipe) if opts.keep_stdin => stdin = pipe,
        _ => {}
    }
    let proc = Rc::new(Proc {
        id,
        pid: child.id(),
        detach: opts.detach,
        child: RefCell::new(child),
        stdin: RefCell::new(stdin),
        stdout,
        stderr,
        readers: RefCell::new(readers),
        status: Cell::new(None),
        timeout: opts.timeout,
        started: Instant::now(),
        timed_out: Cell::new(false),
    });
    state.procs.borrow_mut().retain(|p| p.running());
    state.procs.borrow_mut().push(Rc::clone(&proc));
    if let Some(frame) = state.frames.borrow_mut().last_mut() {
        frame.children.add(Rc::clone(&proc));
    }
    Ok(proc)
}

fn stdio(spec: &SinkSpec) -> Stdio {
    match spec {
        SinkSpec::Discard => Stdio::null(),
        SinkSpec::Capture | SinkSpec::Callback(_) => Stdio::piped(),
    }
}

fn sink(
    lua: &Lua,
    spec: SinkSpec,
    pipe: Option<impl Read + Send + 'static>,
    id: u64,
    stderr: bool,
    tx: &Sender<Inbox>,
    readers: &mut Vec<JoinHandle<()>>,
) -> Result<Sink, String> {
    let Some(mut pipe) = pipe else {
        return Ok(Sink::Discard);
    };
    Ok(match spec {
        SinkSpec::Discard => Sink::Discard,
        SinkSpec::Capture => {
            let buffer = Arc::new(Mutex::new(Vec::new()));
            let out = Arc::clone(&buffer);
            // Append as it arrives: output a background process holds open
            // never reaches its end, and what came before still counts.
            readers.push(std::thread::spawn(move || {
                let mut chunk = [0_u8; 8192];
                while let Ok(n) = pipe.read(&mut chunk) {
                    if n == 0 {
                        break;
                    }
                    if let Ok(mut b) = out.lock() {
                        b.extend_from_slice(&chunk[..n]);
                    }
                }
            }));
            Sink::Capture(buffer)
        }
        SinkSpec::Callback(func) => {
            let tx = tx.clone();
            readers.push(std::thread::spawn(move || {
                let mut chunk = [0_u8; 8192];
                while let Ok(n) = pipe.read(&mut chunk) {
                    if n == 0 {
                        break;
                    }
                    let message = Inbox::Output {
                        handle: id,
                        stderr,
                        chunk: chunk[..n].to_vec(),
                    };
                    if tx.send(message).is_err() {
                        break;
                    }
                }
            }));
            Sink::Callback(lua.create_registry_value(func).map_err(|e| e.to_string())?)
        }
    })
}
