//! `phux lua`: check the Rex-compatible Lua configuration, list what it
//! defines, run its actions and scripts, and export editor definitions.

use std::cell::RefCell;
use std::io::Read;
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
mod types;

/// The verb `phux lua <action>` names when it needs no server socket.
pub(crate) const fn socketless(action: &LuaAction) -> Option<&'static str> {
    match action {
        LuaAction::Check { .. } => Some("lua check"),
        LuaAction::Actions { .. } => Some("lua actions"),
        LuaAction::Keymap { .. } => Some("lua keymap"),
        LuaAction::Types { .. } => Some("lua types"),
        LuaAction::Do { .. } | LuaAction::Script { .. } => None,
    }
}

/// Dispatch `phux lua <action>`.
pub(crate) fn run(args: LuaArgs, socket: Option<PathBuf>) -> ExitCode {
    match args.action {
        LuaAction::Check { config, json } => inspect(config, json, None),
        LuaAction::Actions { config, json } => inspect(config, json, Some(actions)),
        LuaAction::Keymap { config, json } => inspect(config, json, Some(keymap)),
        LuaAction::Types { check } => types::run(check.as_deref()),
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
            let request = DoRequest {
                target,
                pairs,
                eval,
                args_json,
                action,
                session,
                block,
                all,
                run_for: run_for.map(|run_for| run_for.get().as_secs_f64()),
                fail_fast,
                config,
                json,
            };
            run_do(&request, socket)
        }
    }
}

/// The Lua configuration file: `--config`, else `[lua] init`, else
/// `init.lua` beside `config.toml`.
fn config_file(flag: Option<PathBuf>) -> Option<PathBuf> {
    if flag.is_some() {
        return flag;
    }
    let path = phux_config::loader::config_path();
    let dir = path.parent().map_or_else(PathBuf::new, Path::to_path_buf);
    let lua = phux_config::loader::load().map_or_default(|c| c.lua);
    lua.init_path(&dir)
}

fn inspect(config: Option<PathBuf>, json: bool, list: Option<fn(&Loaded, bool)>) -> ExitCode {
    let Some(path) = config_file(config) else {
        error!("no Lua configuration: set [lua] init in config.toml, or pass --config FILE");
        return ExitCode::from(2);
    };
    let loaded = phux_lua::worker::inspect(&path);
    let ok = loaded.error.is_none() && !loaded.diagnostics.iter().any(|d| d.level == Level::Error);
    match list {
        None => check(&loaded, json, ok),
        Some(show) if ok => show(&loaded, json),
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
            "{} actions, {} bindings, {} modes",
            loaded.actions.len(),
            loaded.bindings.len(),
            loaded.modes.len()
        );
        for d in diagnostics {
            outln!("{d}");
        }
        if let Some(e) = &loaded.error {
            outln!("error: {e}");
        }
    }
}

fn actions(loaded: &Loaded, json: bool) {
    let actions = &loaded.actions;
    if json {
        let doc: Vec<Value> = actions
            .iter()
            .map(|a| {
                json!({
                    "name": a.name,
                    "title": a.title,
                    "description": a.description,
                    "category": a.category,
                    "args": a.args,
                    "source": a.source,
                })
            })
            .collect();
        outln!("{:#}", Value::Array(doc));
        return;
    }
    let mut table = Table::new(&["NAME", "TITLE", "ARGS"]);
    for a in actions {
        let args = a.args.as_ref().map_or_default(phux_lua::args::describe);
        table.row([a.name.clone(), a.title.clone(), args]);
    }
    if table.is_empty() {
        table.line("No Lua actions. Define one with rex.action.");
    }
    table.print();
}

fn report_errors(loaded: &Loaded) {
    for d in &loaded.diagnostics {
        if d.level == Level::Error {
            error!("{}: {d}", loaded.path.display());
        }
    }
    if let Some(e) = &loaded.error {
        error!("{}: {e}", loaded.path.display());
    }
}

fn keymap(loaded: &Loaded, json: bool) {
    if json {
        let rows: Vec<Value> = loaded
            .bindings
            .iter()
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
        outln!("{:#}", Value::Array(rows));
        return;
    }
    let mut table = Table::new(&["KEY", "PHUX", "ACTION", "SOURCE"]);
    for b in &loaded.bindings {
        table.row([
            b.key.to_string(),
            b.key.to_phux(),
            b.action.as_deref().unwrap_or("(function)").to_owned(),
            b.source.clone().unwrap_or_default(),
        ]);
    }
    if table.is_empty() {
        table.line("No Lua bindings. Use rex.bind or see `phux config keys` for defaults.");
    }
    table.print();
}

struct DoRequest {
    target: Option<String>,
    pairs: Vec<String>,
    eval: Option<String>,
    args_json: Option<String>,
    action: Option<String>,
    session: Option<String>,
    block: Option<String>,
    all: bool,
    run_for: Option<f64>,
    fail_fast: bool,
    config: Option<PathBuf>,
    json: bool,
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

fn work(request: &DoRequest) -> Result<Work, String> {
    if let Some(code) = &request.eval {
        return Ok(Work::Code(code.clone()));
    }
    let target = request
        .target
        .clone()
        .ok_or_else(|| "name an action or a script, or pass -e CODE".to_owned())?;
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

fn read_json_arg(text: &str) -> Result<Value, String> {
    let body = if text == "-" {
        let mut s = String::new();
        std::io::stdin()
            .read_to_string(&mut s)
            .map_err(|e| format!("reading --args from stdin: {e}"))?;
        s
    } else if let Some(file) = text.strip_prefix('@') {
        std::fs::read_to_string(file).map_err(|e| format!("reading {file}: {e}"))?
    } else {
        text.to_owned()
    };
    serde_json::from_str(&body).map_err(|e| format!("--args is not JSON: {e}"))
}

fn arguments(request: &DoRequest, schema: Option<&Value>) -> Result<Args, String> {
    let mut args = match &request.args_json {
        Some(text) => match read_json_arg(text)? {
            Value::Object(map) => map,
            _ => return Err("--args must be a JSON object".to_owned()),
        },
        None => Args::new(),
    };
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

/// The CLI's host: the server through [`phux_lua::PhuxHost`]; config
/// actions for a script's `rex.invoke`; no client.
struct CliHost {
    server: Rc<phux_lua::PhuxHost>,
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
            let path = config_file(self.config.clone()).ok_or_else(|| {
                ApiError::not_found(format!("unknown action {}", crate::output::quoted(name)))
            })?;
            *loaded = Some(load_config(
                &path,
                Rc::new(Forward(Rc::clone(&self.server))),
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

/// A [`phux_lua::PhuxHost`] behind an `Rc`, for the configuration runtime a
/// script invokes actions in.
struct Forward(Rc<phux_lua::PhuxHost>);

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

fn run_do(request: &DoRequest, socket: Option<PathBuf>) -> ExitCode {
    match do_inner(request, socket) {
        Ok(end) => finish(&end, request.json),
        Err(message) => {
            error!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn do_inner(request: &DoRequest, socket: Option<PathBuf>) -> Result<ScriptEnd, String> {
    let work = work(request)?;
    let socket = socket
        .or_else(phux_lua::default_socket)
        .ok_or_else(|| "no phux server socket".to_owned())?;
    let server = phux_lua::PhuxHost::connect(&socket).map_err(|e| e.to_string())?;
    let block = request
        .block
        .clone()
        .or_else(|| {
            std::env::var("PHUX_TERMINAL_ID")
                .ok()
                .filter(|s| !s.is_empty())
        })
        .map(|b| rex_id("block", &b));
    let session = request
        .session
        .as_deref()
        .map(|s| rex_id("session", s))
        .or_else(|| block.as_deref().and_then(|b| server.session_of_block(b)));
    let host = Rc::new(CliHost {
        server: Rc::new(server),
        config: request.config.clone(),
        loaded: RefCell::new(None),
    });
    let mut scope = Scope::new(Origin::Cli);
    scope.session_id.clone_from(&session);
    scope.block_id.clone_from(&block);
    match work {
        Work::Action(name) => run_config_action(request, &host, &name, &scope),
        Work::File(path) => run_script(request, &host, Some(&path), None, session, block),
        Work::Code(code) => run_script(request, &host, None, Some(&code), session, block),
    }
}

fn load_config(path: &Path, host: Rc<dyn Host>) -> Result<Runtime, ApiError> {
    let runtime = Runtime::new(Kind::Config, host, Options::default().with_rex_bin())
        .map_err(|e| ApiError::new("internal", e.to_string()))?;
    runtime
        .load_file(path)
        .map_err(|e| ApiError::new("config", format!("{}: {e}", path.display())))?;
    Ok(runtime)
}

fn run_config_action(
    request: &DoRequest,
    host: &Rc<CliHost>,
    name: &str,
    scope: &Scope,
) -> Result<ScriptEnd, String> {
    let path = config_file(request.config.clone()).ok_or_else(|| {
        "no Lua configuration: set [lua] init in config.toml, or pass --config FILE".to_owned()
    })?;
    let runtime = load_config(&path, Rc::clone(host) as Rc<dyn Host>).map_err(|e| e.message)?;
    perform(&runtime, request, name, scope)
}

fn perform(
    runtime: &Runtime,
    request: &DoRequest,
    name: &str,
    scope: &Scope,
) -> Result<ScriptEnd, String> {
    let action = runtime
        .actions()
        .into_iter()
        .find(|a| a.name == name)
        .ok_or_else(|| match &request.action {
            Some(_) => format!(
                "script did not define action {}",
                crate::output::quoted(name)
            ),
            None => format!(
                "unknown action {}; `phux lua actions` lists them",
                crate::output::quoted(name)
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
    path: Option<&str>,
    code: Option<&str>,
    session: Option<String>,
    block: Option<String>,
) -> Result<ScriptEnd, String> {
    let options = Options {
        args: arguments(request, None)?,
        session_id: session,
        block_id: block,
        listen_all: request.all,
        run_for: request
            .run_for
            .filter(|s| *s > 0.0)
            .map(Duration::from_secs_f64),
        fail_fast: request.fail_fast,
        ..Options::default().with_rex_bin()
    };
    let runtime = Runtime::new(Kind::Script, Rc::clone(host) as Rc<dyn Host>, options)
        .map_err(|e| e.to_string())?;
    let end = match (path, code) {
        (Some("-"), _) => {
            let mut text = String::new();
            std::io::stdin()
                .read_to_string(&mut text)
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
    let mut scope = Scope::new(Origin::Cli);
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
