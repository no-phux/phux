use std::cell::RefCell;
use std::rc::Rc;

use serde_json::{Value, json};

use crate::host::{Answer, ApiError, Args, Host, Level, Origin, Prompt, Scope};
use crate::runtime::{Kind, Options, Runtime};

/// Records every call and answers from a script of replies.
#[derive(Default)]
struct Fake {
    calls: RefCell<Vec<(String, Value)>>,
    performed: RefCell<Vec<(String, Value)>>,
    logs: RefCell<Vec<String>>,
    answer: RefCell<Option<Answer>>,
}

impl Host for Fake {
    fn call(&self, method: &str, args: Args) -> Result<Value, ApiError> {
        self.calls
            .borrow_mut()
            .push((method.to_owned(), Value::Object(args.clone())));
        match method {
            "session.view" => Ok(json!({"session_id": args.get("session_id"), "windows": []})),
            "server.status" => Ok(Value::Null),
            _ => Err(ApiError::not_found(format!("no {method}"))),
        }
    }

    fn perform(&self, action: &str, args: Args, _scope: &Scope) -> Result<Value, ApiError> {
        self.performed
            .borrow_mut()
            .push((action.to_owned(), Value::Object(args)));
        Ok(Value::Null)
    }

    fn prompt(&self, _prompt: &Prompt, _scope: &Scope) -> Answer {
        self.answer
            .borrow_mut()
            .take()
            .unwrap_or_else(|| Answer::none("cancelled"))
    }

    fn listen(&self, _: &crate::Listen, events: crate::EventSink) -> Result<(), ApiError> {
        assert!(events.send(crate::HostEvent {
            name: "block_closed".into(),
            session_id: None,
            block_id: Some("block:7".into()),
            fields: Args::new(),
        }));
        Ok(())
    }

    fn log(&self, level: Level, message: &str) {
        self.logs
            .borrow_mut()
            .push(format!("{} {message}", level.as_str()));
    }
}

fn config(code: &str) -> (Runtime, Rc<Fake>) {
    let fake = Rc::new(Fake::default());
    let rt = Runtime::new(Kind::Config, fake.clone(), Options::default())
        .unwrap_or_else(|e| panic!("{e}"));
    if let Err(e) = rt.load_str("init.lua", code) {
        panic!("load failed: {e}");
    }
    (rt, fake)
}

fn scope() -> Scope {
    Scope {
        session_id: Some("session:work".to_owned()),
        block_id: Some("block:7".to_owned()),
        client_id: None,
        origin: Origin::Key,
        server: None,
    }
}

#[test]
fn bad_filters_cannot_select_every_binding() {
    let (rt, _) = config(
        r#"
rex.bind("ctrl+h", function() end)
rex.bind("pick/ctrl+h", "pane.split", {direction="down"})
assert(#rex.bindings({key="control+h"}) == 2)
local rows = rex.bindings({key="ctrl+h", mode="pick", action="pane.split"})
assert(#rows == 1 and rows[1].args.direction == "down")
for _,key in ipairs({"", "ctrl+", "pick/ctrl+h"}) do
    for _,row in ipairs(rex.bindings({key=key})) do rex.unbind(row) end
end
assert(#rex.modes() == 1)
"#,
    );
    assert_eq!(rt.bindings().len(), 2);
    assert_eq!(rt.modes()[0].name, "pick");
    assert_eq!(rt.diagnostics().len(), 3);
}

#[test]
fn bindings_record_keys_and_sources() {
    let (rt, _) = config(
        r#"
rex.bind("Cmd+Shift+D", "pane.split", { direction = "down" })
rex.bind("ctrl+b>c", "client.tab.new")
rex.bind("resize/h", "pane.resize", { direction = "left" })
rex.unbind("ctrl+b>c")
"#,
    );
    let b = rt.bindings();
    assert_eq!(b.len(), 2);
    assert_eq!(b[0].key.key(), "shift+cmd+d");
    assert_eq!(b[0].action.as_deref(), Some("pane.split"));
    assert_eq!(b[0].args, Some(json!({"direction": "down"})));
    assert_eq!(b[0].source.as_deref(), Some("init.lua:2"));
    assert_eq!(b[1].key.mode.as_deref(), Some("resize"));
    assert_eq!(rt.unbound().len(), 1);
}

#[test]
fn bindings_can_be_inspected_and_removed() {
    let (rt, _) = config(
        r#"
rex.bind("ctrl+b>c", "a")
rex.bind("ctrl+b>d", "b")
rex.bind("ctrl+x", "c")
for _, b in ipairs(rex.bindings()) do
  if b.key:find("ctrl+b>", 1, true) == 1 then rex.unbind(b) end
end
assert(#rex.bindings{ action = "c" } == 1)
"#,
    );
    assert_eq!(rt.bindings().len(), 1);
}

#[test]
fn rejected_replacement_keeps_the_original_action() {
    let (rt, _) = config(
        r#"
rex.action{name="go", title="Good", run=function() return 5 end}
assert(not pcall(rex.action, {name="go", title="Bad", category={}, run=function() end}))
"#,
    );
    assert!(rt.diagnostics().is_empty());
    assert_eq!(rt.run_action("go", Args::new(), &scope()), Ok(json!(5)));
}

#[test]
fn actions_run_with_ctx_and_queue_client_actions() {
    let (rt, fake) = config(
        r#"
rex.action{
  name = "focus_mode", title = "Focus", args = { n = "number?" },
  run = function(ctx, args)
    rex.client.queue("pane.zoom")
    return { session = ctx.session_id, block = ctx.block_id, origin = ctx.origin, n = args.n }
  end,
}
"#,
    );
    let mut args = Args::new();
    args.insert("n".to_owned(), json!(2));
    let out = rt.run_action("focus_mode", args, &scope());
    assert_eq!(
        out,
        Ok(json!({"session": "session:work", "block": "block:7", "origin": "key", "n": 2}))
    );
    assert_eq!(
        fake.performed.borrow().as_slice(),
        &[("pane.zoom".to_owned(), json!({}))]
    );
    let mut bad = Args::new();
    bad.insert("bogus".to_owned(), json!(1));
    assert!(rt.run_action("focus_mode", bad, &scope()).is_err());
}

#[test]
fn a_failed_action_discards_its_queue() {
    let (rt, fake) = config(
        r#"rex.action{ name = "x", title = "X", run = function() rex.client.queue("pane.zoom") error("no", 0) end }"#,
    );
    assert!(rt.run_action("x", Args::new(), &scope()).is_err());
    assert!(fake.performed.borrow().is_empty());
}

#[test]
fn session_calls_fill_the_session_and_fail_softly() {
    let (rt, fake) = config(
        r#"
rex.action{ name = "v", title = "V", run = function(ctx)
  local view = rex.session.view{}
  local r, err = rex.call("nope.method")
  local p = rex.block.call("com.superlogical.terminal", "process", {})
  return { id = view.session_id, err = err, p = p == nil }
end }
"#,
    );
    let out = rt
        .run_action("v", Args::new(), &scope())
        .unwrap_or_default();
    assert_eq!(out["id"], json!("session:work"));
    assert_eq!(out["err"], json!("no nope.method (code=not_found)"));
    let calls = fake.calls.borrow();
    assert_eq!(calls[2].0, "com.superlogical.terminal.process");
    assert_eq!(
        calls[2].1,
        json!({"session_id": "session:work", "block_id": "block:7"})
    );
}

#[test]
fn load_time_rules_match_rex() {
    let fake = Rc::new(Fake::default());
    let rt = Runtime::new(Kind::Config, fake, Options::default()).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        rt.load_str(
            "init.lua",
            "local v, err = rex.session.view{} assert(v == nil and err)"
        )
        .is_ok()
    );
    assert!(
        rt.load_str(
            "init.lua",
            "assert(rex.sleep == nil and rex.after == nil and rex.args == nil)"
        )
        .is_ok()
    );
    assert!(rt
        .load_str("init.lua", "rex.action{ name = 'later', title = 'L', run = function() rex.action{ name = 'x', title = 'x', run = print } end }")
        .is_ok());
    let err = rt.run_action("later", Args::new(), &scope());
    assert!(matches!(err, Err(e) if e.to_string().contains("cannot be added while it runs")));
    assert!(
        rt.load_str(
            "init.lua",
            "rex.action{ name = 'Bad', title = 'b', run = print }"
        )
        .is_err()
    );
}

#[test]
fn popen_and_execute_are_refused() {
    let (rt, _) = config("ok1 = not pcall(io.popen, 'ls') ok2 = not pcall(os.execute, 'ls')");
    let ok: (bool, bool) = (
        rt.lua().globals().get("ok1").unwrap_or(false),
        rt.lua().globals().get("ok2").unwrap_or(false),
    );
    assert_eq!(ok, (true, true));
}

#[test]
fn exec_runs_argv_and_reports_status() {
    let (rt, _) = config(
        r#"
local r = rex.exec({ "sh", "-c", "printf out; printf err >&2; exit 3" }, { stdin = "x" })
assert(r.code == 3 and r.stdout == "out" and r.stderr == "err" and r.ok == false, r.stdout)
local t = rex.exec({ "sleep", "5" }, { timeout = 0.1 })
assert(t.timed_out and not t.ok and t.signal == "SIGTERM", tostring(t.signal))
local e = rex.exec({ "env" }, { env = { REX_TEST = "1" }, clear_env = true })
assert(e.stdout:find("REX_TEST=1"), e.stdout)
local none, err = rex.exec({ "/nonexistent/program" })
assert(none == nil and err)
local h = rex.exec.start({ "cat" }, { stdin = true })
assert(h:write("hi") and h:running())
h:close_stdin()
local hr = h:wait(5)
assert(hr.stdout == "hi", hr.stdout)
"#,
    );
    assert!(rt.diagnostics().is_empty(), "{:?}", rt.diagnostics());
}

/// Large stdin to a command that echoes it, and a command that leaves a
/// background child holding its output, both return.
#[test]
fn exec_neither_deadlocks_on_stdin_nor_waits_for_grandchildren() {
    let started = std::time::Instant::now();
    let (rt, _) = config(
        r#"
local big = string.rep("x", 400000)
local r = rex.exec({ "cat" }, { stdin = big, timeout = 10 })
assert(#r.stdout == #big and r.ok, #r.stdout)
local g = rex.exec({ "sh", "-c", "printf hi; sleep 5 &" }, { timeout = 10 })
assert(g.ok and g.stdout == "hi", g.stdout)
"#,
    );
    assert!(rt.diagnostics().is_empty(), "{:?}", rt.diagnostics());
    assert!(started.elapsed() < std::time::Duration::from_secs(4));
}

/// A budgeted load stops a file that loops, or waits on a command, past it.
#[test]
fn a_load_budget_stops_runaway_files() {
    let budgeted = || {
        let options = Options {
            load_budget: Some(std::time::Duration::from_millis(300)),
            ..Options::default()
        };
        Runtime::new(Kind::Config, Rc::new(Fake::default()), options)
            .unwrap_or_else(|e| panic!("{e}"))
    };
    let started = std::time::Instant::now();
    let looping = budgeted().load_str("init.lua", "while true do end");
    assert!(
        looping.is_err_and(|e| e.to_string().contains("longer than")),
        "the loop was not stopped"
    );
    let rt = budgeted();
    rt.load_str(
        "init.lua",
        r#"r = rex.exec({ "sleep", "10" }); rex.bind("ctrl+x", "pane.zoom")"#,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(rt.bindings().len(), 1);
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

#[test]
fn picker_rejects_rows_beyond_the_sequence_border() {
    config(
        r#"
local items = { "first", [9999999] = "lost" }
local ok, err = pcall(rex.ui.pick, { title = "Sparse", items = items })
assert(not ok and tostring(err):find("items[9999999]", 1, true), tostring(err))
"#,
    );
}

#[test]
fn oversized_picker_is_rejected_before_reading_item_fields() {
    config(
        r#"
local bad = setmetatable({}, { __index = function() error("unexpected field read") end })
local items = {}
for i = 1, 2001 do items[i] = bad end
local ok, err = pcall(rex.ui.pick, { title = "Large", items = items })
assert(not ok and tostring(err):find("2001 entries"), tostring(err))
"#,
    );
}

#[test]
fn prompts_go_to_the_host() {
    let (rt, fake) = config(
        r#"
rex.action{ name = "ask", title = "Ask", run = function()
  local id = rex.ui.pick{ title = "Pick", items = { "a", { id = "b", title = "Bee" } } }
  local none, why = rex.ui.input{ title = "Name" }
  return { id = id, why = why }
end }
"#,
    );
    *fake.answer.borrow_mut() = Some(Answer::Id("b".to_owned()));
    assert_eq!(
        rt.run_action("ask", Args::new(), &scope()),
        Ok(json!({"id": "b", "why": "cancelled"}))
    );
}

#[test]
fn require_finds_modules_beside_the_config() {
    let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
    let ext = dir.path().join("extensions");
    std::fs::create_dir_all(ext.join("thing")).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(
        ext.join("thing/init.lua"),
        "return { here = debug.getinfo(1, 'S').source }",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let init = dir.path().join("init.lua");
    std::fs::write(&init, "found = require('extensions.thing').here")
        .unwrap_or_else(|e| panic!("{e}"));
    let fake = Rc::new(Fake::default());
    let rt = Runtime::new(Kind::Config, fake, Options::default()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(rt.load_file(&init), Ok(()));
    let found: String = rt.lua().globals().get("found").unwrap_or_default();
    assert!(
        found.starts_with('@') && found.ends_with("extensions/thing/init.lua"),
        "{found}"
    );
}

#[test]
fn key_functions_fall_through_until_handled() {
    let (rt, _) = config(
        r#"
seen = {}
rex.bind("ctrl+g", function(ctx, ev) seen[#seen + 1] = "old " .. ev.keybinding return true end)
local function once()
    seen[#seen + 1] = "new"
    rex.unbind("ctrl+g", once)
    return false
end
rex.bind("ctrl+g", once)
"#,
    );
    let id = rt.bindings()[1].id;
    assert_eq!(rt.press(id, &scope(), &[]), Ok(true));
    assert_eq!(rt.press(id, &scope(), &[]), Ok(false));
    let seen: Vec<String> = rt.lua().load("return seen").eval().unwrap_or_default();
    assert_eq!(seen, vec!["new".to_owned(), "old ctrl+g".to_owned()]);
}

fn script(code: &str) -> (crate::runtime::ScriptEnd, Rc<Fake>) {
    let fake = Rc::new(Fake::default());
    let options = Options {
        session_id: Some("session:work".to_owned()),
        ..Options::default()
    };
    let rt = Runtime::new(Kind::Script, fake.clone(), options).unwrap_or_else(|e| panic!("{e}"));
    (rt.run_script_str("script", code), fake)
}

#[test]
fn scripts_return_values_and_stop() {
    let (end, _) = script("return { n = 1, s = rex.session_id }");
    assert_eq!(end.result, json!({"n": 1, "s": "session:work"}));
    let (end, _) = script("rex.stop(4) error('not reached')");
    assert_eq!(end.code, 4);
    let (end, _) = script("error('boom', 0)");
    assert_eq!((end.code, end.error.as_deref()), (1, Some("boom")));
}

#[test]
fn invalid_durations_are_catchable_lua_errors() {
    let (end, _) = script(
        r"
assert(not pcall(rex.sleep, math.huge))
assert(not pcall(rex.after, 1e100, print))
assert(not pcall(rex.every, 1e-30, print))
local result, message = rex.exec({'true'}, {timeout = math.huge})
assert(result == nil and message:find('invalid duration'))
return 'caught'
",
    );
    assert_eq!(end.result, json!("caught"), "{:?}", end.error);
}

#[test]
fn callback_failures_name_the_hook_and_allow_later_handlers() {
    let (end, fake) = script(
        r"
rex.after(0, function() error('tick', 0) end)
rex.on('block_closed', function() error('closed', 0) end)
rex.on('block_closed', function(ctx) rex.stop(ctx.block_id == 'block:7' and 7 or 1) end)
rex.after(1, function() rex.stop(2) end)
",
    );
    assert_eq!(end.code, 7);
    assert_eq!(
        *fake.logs.borrow(),
        ["error timer: tick", "error block_closed: closed"]
    );
}

#[test]
fn script_timers_run_until_stopped() {
    let (end, _) = script(
        r"
local n = 0
local t = rex.every(0.01, function() n = n + 1 if n == 3 then rex.stop(n) end end)
rex.after(0, function() assert(t:active()) end)
",
    );
    assert_eq!(end.code, 3);
}

#[test]
fn script_queue_performs_at_once() {
    let (end, fake) = script("rex.client.queue('pane.zoom', { x = 1 })");
    assert_eq!(end.code, 0);
    assert_eq!(
        fake.performed.borrow().as_slice(),
        &[("pane.zoom".to_owned(), json!({"x": 1}))]
    );
}
