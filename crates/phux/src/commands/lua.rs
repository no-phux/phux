//! `phux lua`: check the Rex-compatible Lua configuration, list what it
//! defines, run its actions and scripts, and export editor definitions.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;

use phux_lua::worker::Loaded;
use phux_lua::{ApiError, Args, Host, Kind, Level, Options, Origin, Runtime, Scope, ScriptEnd};
use serde_json::{Value, json};

use crate::commands::{LuaAction, LuaArgs};
use crate::human::Table;

mod plugin_script;
mod serve;
mod types;

/// The verb `phux lua <action>` names when it needs no server socket.
pub(crate) const fn socketless(action: &LuaAction) -> Option<&'static str> {
    match action {
        LuaAction::Check { .. } => Some("lua check"),
        LuaAction::Actions { .. } => Some("lua actions"),
        LuaAction::Keymap { .. } => Some("lua keymap"),
        LuaAction::Types { .. } => Some("lua types"),
        LuaAction::Do { .. } | LuaAction::Script { .. } | LuaAction::Serve { .. } => None,
    }
}

/// Dispatch `phux lua <action>`.
pub(crate) fn run(args: LuaArgs, socket: Option<PathBuf>) -> ExitCode {
    match args.action {
        LuaAction::Check { config, json } => inspect(config, json, None),
        LuaAction::Actions { config, json } => inspect(config, json, Some(actions)),
        LuaAction::Keymap { config, json } => inspect(config, json, Some(keymap)),
        LuaAction::Types { check } => types::run(check.as_deref()),
        LuaAction::Serve { host } => serve::run(host.as_deref(), socket),
        LuaAction::Script { path, capabilities } => {
            plugin_script::run(&path, capabilities.as_deref(), socket)
        }
        LuaAction::Do {
            target,
            pairs,
            eval,
            args_json,
            action,
            session,
            block,
            all,
            run_for,
            fail_fast,
            config,
            json,
        } => {
            // With -e there is no target: a first KEY=VALUE is an argument.
            let (target, pairs) = match (eval.is_some(), target) {
                (true, Some(first)) => (None, std::iter::once(first).chain(pairs).collect()),
                (_, target) => (target, pairs),
            };
            let result = work(target, eval).and_then(|work| {
                if matches!(work, Work::Action(_)) && action.is_some() {
                    return Err("--action requires a script path, stdin (-), or -e CODE".to_owned());
                }
                let request = DoRequest {
                    json,
                    pairs,
                    args: read_args(&work, args_json.as_deref())?,
                    action,
                    session,
                    block,
                    all,
                    run_for: run_for.map(super::duration::DurationArg::get),
                    fail_fast,
                    config,
                };
                do_inner(work, &request, socket)
            });
            match result {
                Ok(end) => finish(&end, json),
                Err(message) => {
                    error!("{message}");
                    ExitCode::FAILURE
                }
            }
        }
    }
}

/// The Lua configuration file: `--config`, else `[lua] init`, else
/// `init.lua` beside `config.toml`.
fn config_file(flag: Option<PathBuf>, invoked: Option<&str>) -> Result<PathBuf, ApiError> {
    if let Some(path) = flag {
        return Ok(path);
    }
    let path = phux_config::loader::config_path();
    let cfg = phux_config::loader::load_from(&path)
        .map_err(|e| ApiError::new("config", e.to_string()))?;
    let dir = path.parent().unwrap_or_else(|| Path::new(""));
    cfg.lua.init_path(dir).ok_or_else(|| {
        let message = invoked.map_or_else(
            || {
                "no Lua configuration: set [lua] init in config.toml, or pass --config FILE"
                    .to_owned()
            },
            |name| format!("unknown action {}", crate::output::quoted(name)),
        );
        ApiError::not_found(message)
    })
}

fn inspect(config: Option<PathBuf>, json: bool, list: Option<fn(Loaded, bool)>) -> ExitCode {
    let path = match config_file(config, None) {
        Ok(path) => path,
        Err(e) => {
            error!("{}", e.message);
            return ExitCode::from(2);
        }
    };
    let loaded = phux_lua::worker::inspect_for_report(&path, json);
    let ok = loaded.error.is_none() && !loaded.diagnostics.iter().any(|d| d.level == Level::Error);
    match list {
        None => check(&loaded, json, ok),
        Some(show) if ok => show(loaded, json),
        Some(_) => report_errors(&loaded),
    }
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn check(loaded: &Loaded, json: bool, ok: bool) {
    let diagnostics = &loaded.diagnostics;
    if json {
        let doc = json!({
            "file": loaded.path,
            "rex_api": phux_lua::API_REVISION,
            "actions": loaded.actions.len(),
            "bindings": loaded.bindings.len(),
            "removals": loaded.unbound.len(),
            "modes": loaded.modes.len(),
            "settings": loaded.settings,
            "error": loaded.error,
            "diagnostics": diagnostics.iter().map(|d| json!({
                "level": d.level.as_str(),
                "source": d.source,
                "message": d.message,
            })).collect::<Vec<_>>(),
            "ok": ok,
        });
        outln!("{doc:#}");
    } else {
        outln!("{}", loaded.path.display());
        outln!(
            "Actions: {}  Bindings: {}  Removals: {}  Modes: {}  Settings: {}",
            loaded.actions.len(),
            loaded.bindings.len(),
            loaded.unbound.len(),
            loaded.modes.len(),
            loaded.settings.len()
        );
        for d in diagnostics {
            outln!("{d}");
        }
        if let Some(e) = &loaded.error {
            outln!("error: {e}");
            outln!("Loading stopped. Counts include only declarations made before the error.");
        }
    }
}

fn actions(loaded: Loaded, json: bool) {
    if json {
        outln!("{:#}", json!(loaded.actions));
        return;
    }
    let mut table = Table::new(&["NAME", "TITLE", "ARGS", "SOURCE"]);
    for a in loaded.actions {
        let args = a.args.as_ref().map_or_default(phux_lua::args::describe);
        table.row([a.name, a.title, args, a.source.unwrap_or_default()]);
    }
    if table.is_empty() {
        table.line("No Lua actions. Define one with rex.action.");
    }
    table.print();
}

fn report_errors(loaded: &Loaded) {
    let path = loaded.path.to_string_lossy();
    for d in &loaded.diagnostics {
        if d.level == Level::Error {
            let source = d.source.as_deref().unwrap_or(&path);
            let full = config_location(&path, source);
            error!("{}: {}", full.as_deref().unwrap_or(source), d.message);
        }
    }
    if let Some(e) = &loaded.error {
        error!("{}", config_error(&loaded.path, e));
    }
}

fn config_error(path: &Path, error: &str) -> String {
    let path = path.to_string_lossy();
    // The separator can also occur in the filename or the message.
    for (end, _) in error.match_indices(": ") {
        let (source, suffix) = error.split_at(end);
        if let Some(full) = config_location(&path, source) {
            return format!("{full}{suffix}");
        }
    }
    format!("{path}: {error}")
}

// Diagnostics are config-relative; Lua abbreviates long runtime paths with `...`.
fn config_location(path: &str, source: &str) -> Option<String> {
    let (file, line) = source.rsplit_once(':')?;
    line.parse::<u32>().ok()?;
    let local = file == path
        || Path::new(path).file_name().is_some_and(|name| name == file)
        || file
            .strip_prefix("...")
            .is_some_and(|tail| lua_suffix(path, tail));
    local.then(|| format!("{path}:{line}"))
}

// Lua 5.1 luaO_chunkid reserves 8 bytes of LUA_IDSIZE (60) or lexer MAXSRC
// (80). Match mlua's lossy decoding when the cut splits a UTF-8 character.
fn lua_suffix(path: &str, tail: &str) -> bool {
    let bytes = path.as_bytes();
    [52, 72].into_iter().any(|keep| {
        bytes.len() > keep && String::from_utf8_lossy(&bytes[bytes.len() - keep..]) == tail
    })
}

fn keymap(loaded: Loaded, json: bool) {
    // Match the order in which the client tries a key's bindings.
    let bindings = loaded.bindings.into_iter().rev();
    if json {
        let rows: Value = bindings
            .map(|b| {
                json!({
                    "key": b.key.to_string(),
                    "phux": b.key.to_phux(),
                    "action": b.action,
                    "args": b.args,
                    "source": b.source,
                })
            })
            .collect();
        outln!("{rows:#}");
        return;
    }
    let mut table = Table::new(&["KEY", "PHUX", "ACTION", "SOURCE"]);
    for b in bindings {
        table.row([
            b.key.to_string(),
            b.key.to_phux(),
            b.action.unwrap_or_else(|| "(function)".to_owned()),
            b.source.unwrap_or_default(),
        ]);
    }
    if table.is_empty() {
        table.line("No Lua bindings. Use rex.bind or see `phux config keys` for defaults.");
    }
    table.print();
    let mut modes = Table::new(&["MODE", "EXCLUSIVE", "SOURCE"]);
    for mode in loaded.modes {
        modes.row([
            mode.name,
            mode.exclusive.to_string(),
            mode.source.unwrap_or_default(),
        ]);
    }
    modes.print();
}

struct DoRequest {
    json: bool,
    pairs: Vec<String>,
    args: Args,
    action: Option<String>,
    session: Option<String>,
    block: Option<String>,
    all: bool,
    run_for: Option<Duration>,
    fail_fast: bool,
    config: Option<PathBuf>,
}

/// What `phux lua do` runs.
enum Work {
    /// An action from the configuration.
    Action(String),
    /// A script file, or stdin with `-`.
    File(String),
    /// `-e CODE`.
    Code(String),
}

fn work(target: Option<String>, eval: Option<String>) -> Result<Work, String> {
    if let Some(code) = eval {
        return Ok(Work::Code(code));
    }
    let target = target.ok_or_else(|| "name an action or a script, or pass -e CODE".to_owned())?;
    let script = target == "-"
        || target.contains('/')
        || target.contains('\\')
        || Path::new(&target)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("lua"));
    Ok(if script {
        Work::File(target)
    } else {
        Work::Action(target)
    })
}

fn read_args(work: &Work, source: Option<&str>) -> Result<Args, String> {
    let Some(text) = source else {
        return Ok(Args::new());
    };
    if matches!(work, Work::File(path) if path == "-") && text == "-" {
        return Err("the script and --args cannot both read stdin; use --args @FILE".to_owned());
    }
    let body = if text == "-" {
        std::io::read_to_string(std::io::stdin())
            .map_err(|e| format!("reading --args from stdin: {e}"))?
    } else if let Some(file) = text.strip_prefix('@') {
        std::fs::read_to_string(file).map_err(|e| format!("reading {file}: {e}"))?
    } else {
        text.to_owned()
    };
    match serde_json::from_str(&body).map_err(|e| format!("--args is not JSON: {e}"))? {
        Value::Object(map) => Ok(map),
        _ => Err("--args must be a JSON object".to_owned()),
    }
}

fn arguments(request: &DoRequest, schema: Option<&Value>) -> Result<Args, String> {
    let mut args = request.args.clone();
    for pair in &request.pairs {
        let (key, value) = pair
            .split_once('=')
            .ok_or_else(|| format!("argument {} is not KEY=VALUE", crate::output::quoted(pair)))?;
        args.insert(key.to_owned(), phux_lua::args::coerce(schema, key, value));
    }
    Ok(args)
}

fn rex_id(kind: &str, text: &str) -> String {
    if text.starts_with(&format!("{kind}:")) {
        return text.to_owned();
    }
    format!("{kind}:{}", text.trim_start_matches('@'))
}

/// The CLI's host: the server that [`server`] opens; config
/// actions for a script's `rex.invoke`; no client.
struct CliHost {
    json: bool,
    server: Rc<dyn Host>,
    config: Option<PathBuf>,
    loaded: RefCell<Option<Runtime>>,
}

impl Host for CliHost {
    fn call(&self, method: &str, args: Args) -> Result<Value, ApiError> {
        self.server.call(method, args)
    }

    fn invoke(&self, name: &str, args: Args, scope: &Scope) -> Result<Value, ApiError> {
        let mut loaded = self.loaded.borrow_mut();
        if loaded.is_none() {
            let path = config_file(self.config.clone(), Some(name))?;
            *loaded = Some(load_config(
                &path,
                Rc::new(Forward(Rc::clone(&self.server))),
                self.json,
            )?);
        }
        let runtime = loaded.as_ref().ok_or_else(|| ApiError::not_found(name))?;
        runtime
            .run_action(name, args, scope)
            .map_err(|e| ApiError::new("failed", e.to_string()))
    }

    fn listen(
        &self,
        listen: &phux_lua::Listen,
        events: phux_lua::EventSink,
    ) -> Result<(), ApiError> {
        self.server.listen(listen, events)
    }

    fn log(&self, level: Level, message: &str) {
        print_log(level, message);
    }
}

/// The server, for the configuration runtime a script invokes actions in.
struct Forward(Rc<dyn Host>);

impl Host for Forward {
    fn call(&self, method: &str, args: Args) -> Result<Value, ApiError> {
        self.0.call(method, args)
    }

    fn log(&self, level: Level, message: &str) {
        print_log(level, message);
    }
}

fn print_log(level: Level, message: &str) {
    match level {
        Level::Error => error!("{message}"),
        Level::Warn => warn!("{message}"),
        Level::Info | Level::Debug => info!("{message}"),
    }
}

/// The host of the server on `socket`, which is connected on first use.
fn server(socket: &Path) -> Result<Rc<dyn Host>, ApiError> {
    #[cfg(feature = "line2")]
    if phux_config::socket::is_line_two(socket) {
        return Ok(Rc::new(phux_lua::BlocksHost::deferred(socket)?));
    }
    Ok(Rc::new(phux_lua::PhuxHost::deferred(socket)?))
}

/// The id of the session that holds a block.
fn session_of_block(server: &dyn Host, block: &str) -> Option<String> {
    let mut args = Args::new();
    args.insert("block_id".to_owned(), block.into());
    let view = server.call("session.view", args).ok()?;
    Some(view.get("session_id")?.as_str()?.to_owned())
}

fn do_inner(work: Work, request: &DoRequest, socket: Option<PathBuf>) -> Result<ScriptEnd, String> {
    let socket = socket
        .or_else(phux_lua::default_socket)
        .ok_or_else(|| "no phux server socket".to_owned())?;
    let server = server(&socket).map_err(|e| e.to_string())?;
    let mut scope = Scope::new(Origin::Cli);
    scope.block_id = request
        .block
        .clone()
        .or_else(|| crate::environment::own_terminal_id_on(&socket).map(|id| id.to_string()))
        .map(|b| rex_id("block", &b));
    scope.session_id = request
        .session
        .as_deref()
        .map(|s| rex_id("session", s))
        .or_else(|| {
            scope
                .block_id
                .as_deref()
                .and_then(|b| session_of_block(&*server, b))
        });
    let host = Rc::new(CliHost {
        json: request.json,
        server,
        config: request.config.clone(),
        loaded: RefCell::new(None),
    });
    match work {
        Work::Action(name) => run_config_action(request, &host, &name, &scope),
        Work::File(path) => run_script(request, &host, scope, Some(&path), None),
        Work::Code(code) => run_script(request, &host, scope, None, Some(&code)),
    }
}

fn load_config(path: &Path, host: Rc<dyn Host>, json: bool) -> Result<Runtime, ApiError> {
    let options = Options {
        reserve_stdout: json,
        ..Options::default().with_rex_bin()
    };
    let runtime = Runtime::new(Kind::Config, host, options)
        .map_err(|e| ApiError::new("internal", e.to_string()))?;
    runtime
        .load_file(path)
        .map_err(|e| ApiError::new("config", config_error(path, &e.to_string())))?;
    Ok(runtime)
}

fn run_config_action(
    request: &DoRequest,
    host: &Rc<CliHost>,
    name: &str,
    scope: &Scope,
) -> Result<ScriptEnd, String> {
    let path = config_file(request.config.clone(), None).map_err(|e| e.message)?;
    let runtime =
        load_config(&path, Rc::clone(host) as Rc<dyn Host>, request.json).map_err(|e| e.message)?;
    perform(&runtime, request, name, scope)
}

fn action_list_hint(config: Option<&Path>) -> String {
    let Some(path) = config else {
        return "`phux lua actions`".to_owned();
    };
    let safe = path.to_str().filter(|s| {
        !s.chars()
            .any(|c| c.is_control() || phux_protocol::text::is_bidi_control(c) || c == '`')
    });
    safe.map_or_else(
        || "`phux lua actions` with the same --config".to_owned(),
        |s| format!("`phux lua actions --config={}`", super::sh_quote(s)),
    )
}

fn perform(
    runtime: &Runtime,
    request: &DoRequest,
    name: &str,
    scope: &Scope,
) -> Result<ScriptEnd, String> {
    let action = runtime.action(name).ok_or_else(|| match &request.action {
        Some(_) => format!(
            "script did not define action {}",
            crate::output::quoted(name)
        ),
        None => format!(
            "unknown action {}; {} lists them",
            crate::output::quoted(name),
            action_list_hint(request.config.as_deref())
        ),
    })?;
    let args = arguments(request, action.args.as_ref())?;
    let result = runtime
        .run_action(name, args, scope)
        .map_err(|e| e.to_string())?;
    Ok(ScriptEnd {
        code: 0,
        result,
        error: None,
    })
}

fn run_script(
    request: &DoRequest,
    host: &Rc<CliHost>,
    mut scope: Scope,
    path: Option<&str>,
    code: Option<&str>,
) -> Result<ScriptEnd, String> {
    let options = Options {
        reserve_stdout: request.json,
        args: arguments(request, None)?,
        session_id: scope.session_id.take(),
        block_id: scope.block_id.clone(),
        listen_all: request.all,
        run_for: request.run_for.filter(|d| !d.is_zero()),
        fail_fast: request.fail_fast,
        ..Options::default().with_rex_bin()
    };
    let runtime = Runtime::new(Kind::Script, Rc::clone(host) as Rc<dyn Host>, options)
        .map_err(|e| e.to_string())?;
    let end = match (path, code) {
        (Some("-"), _) => {
            let text = std::io::read_to_string(std::io::stdin())
                .map_err(|e| format!("reading the script from stdin: {e}"))?;
            runtime.run_script_str("stdin", &text)
        }
        (Some(path), _) => runtime.run_script_file(Path::new(path)),
        (None, Some(code)) => runtime.run_script_str("eval", code),
        (None, None) => return Err("nothing to run".to_owned()),
    };
    if end.error.is_some() || end.code != 0 {
        return Ok(end);
    }
    let Some(action) = &request.action else {
        return Ok(end);
    };
    scope.session_id = runtime.session_id();
    perform(&runtime, request, action, &scope)
}

fn finish(end: &ScriptEnd, json: bool) -> ExitCode {
    if let Some(message) = &end.error {
        error!("{message}");
        return ExitCode::from(u8::try_from(end.code).unwrap_or(1));
    }
    if !end.result.is_null() {
        if json {
            outln!("{:#}", end.result);
        } else if let Value::String(s) = &end.result {
            outln!("{s}");
        } else {
            outln!("{}", end.result);
        }
    }
    ExitCode::from(u8::try_from(end.code).unwrap_or(1))
}
