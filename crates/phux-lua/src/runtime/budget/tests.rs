use std::rc::Rc;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::Budget;
use crate::host::{ApiError, Args, Host, Level, Origin, Scope};
use crate::runtime::{Kind, Options, RunError, Runtime};

struct Quiet;

impl Host for Quiet {
    fn call(&self, method: &str, _args: Args) -> Result<Value, ApiError> {
        Err(ApiError::not_found(method))
    }

    fn log(&self, _level: Level, _message: &str) {}
}

fn runtime(kind: Kind, budget: Budget) -> Runtime {
    let options = Options {
        budget,
        ..Options::default()
    };
    Runtime::new(kind, Rc::new(Quiet), options).unwrap_or_else(|e| panic!("{e}"))
}

const INSTRUCTIONS: Budget = Budget {
    instructions: Some(1_000_000),
    memory: None,
};

const MEMORY: Budget = Budget {
    instructions: None,
    memory: Some(8 << 20),
};

fn tripped(result: Result<(), RunError>, which: &str) {
    match result {
        Err(RunError::Budget(message)) => assert!(
            message.starts_with(&format!("budget exceeded: {which}:")),
            "{message}"
        ),
        other => panic!("expected the {which} budget to trip, got {other:?}"),
    }
}

/// An infinite loop stops with an error naming the instruction budget, and
/// so does one that catches the error and loops again, in any way Lua 5.1
/// can catch one.
#[test]
fn the_instruction_budget_stops_infinite_loops() {
    let started = Instant::now();
    for code in [
        "while true do end",
        "local function f() return f() end f()",
        "while true do pcall(function() while true do end end) end",
        "while true do xpcall(function() while true do end end, function(e) return e end) end",
        "while true do coroutine.resume(coroutine.create(function() while true do end end)) end",
        "coroutine.wrap(function() while true do end end)()",
        "while true do pcall(pcall, function() while true do end end) end",
    ] {
        let rt = runtime(Kind::Config, INSTRUCTIONS);
        tripped(rt.load_str("init.lua", code), "instructions");
        let diagnostics = rt.diagnostics();
        assert!(
            diagnostics[0].message.contains("1000000 Lua instructions"),
            "{code}: {diagnostics:?}"
        );
    }
    assert!(started.elapsed() < Duration::from_secs(10));
}

/// Each action, key, handler, and timer gets the whole budget: work under it
/// runs every time, and a tripped action doesn't poison the next.
#[test]
fn the_instruction_budget_is_per_piece_of_work() {
    let rt = runtime(Kind::Config, INSTRUCTIONS);
    rt.load_str(
        "init.lua",
        r#"
rex.action{ name = "count", title = "Count", run = function()
  local n = 0
  for i = 1, 100000 do n = n + i end
  return n
end }
rex.action{ name = "spin", title = "Spin", run = function() while true do end end }
"#,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let scope = Scope::new(Origin::Cli);
    for _ in 0..20 {
        let value = rt.run_action("count", Args::new(), &scope);
        assert_eq!(value, Ok(Value::from(5_000_050_000_u64)));
    }
    assert!(matches!(
        rt.run_action("spin", Args::new(), &scope),
        Err(RunError::Budget(_))
    ));
    assert!(rt.run_action("count", Args::new(), &scope).is_ok());
}

/// Lua can't take the counting hook away.
#[test]
fn a_budget_keeps_its_hook() {
    let rt = runtime(Kind::Config, INSTRUCTIONS);
    let result = rt.load_str("init.lua", "debug.sethook() while true do end");
    assert!(
        result
            .as_ref()
            .is_err_and(|e| e.to_string().contains("debug.sethook")),
        "{result:?}"
    );
}

/// Allocation bombs stop at the memory budget, with an error naming it.
#[test]
fn the_memory_budget_stops_allocation_bombs() {
    for code in [
        "local s = string.rep('x', 64 * 1024 * 1024)",
        "local t = {} while true do t[#t + 1] = string.rep('x', 1024) .. #t end",
        "local s = 'x' while true do s = s .. s end",
        "local t = {} for i = 1, 1e9 do t[i] = i end",
    ] {
        let rt = runtime(Kind::Config, MEMORY);
        tripped(rt.load_str("init.lua", code), "memory");
    }
}

/// A script stopped by its budget ends with status 1 and the budget's name.
#[test]
fn a_script_reports_its_budget() {
    let rt = runtime(Kind::Script, INSTRUCTIONS);
    let end = rt.run_script_str("spin", "while true do end");
    assert_eq!(end.code, 1);
    let error = end.error.unwrap_or_default();
    assert!(
        error.starts_with("budget exceeded: instructions:"),
        "{error}"
    );
}

/// Without a budget nothing is counted or taken away, as in Rex.
#[test]
fn no_budget_changes_nothing() {
    let rt = runtime(Kind::Config, Budget::default());
    rt.load_str(
        "init.lua",
        r"
assert(debug.gethook() == nil)
debug.sethook(function() end, '', 1000)
debug.sethook()
local n = 0
for i = 1, 3000000 do n = n + 1 end
local big = string.rep('x', 32 * 1024 * 1024)
",
    )
    .unwrap_or_else(|e| panic!("{e}"));
}

/// The client's load budget can't be caught either: before the meter, a
/// file that looped inside `pcall` held the Lua thread forever.
#[test]
fn a_load_budget_cannot_be_caught() {
    let options = Options {
        load_budget: Some(Duration::from_millis(200)),
        ..Options::default()
    };
    let rt = Runtime::new(Kind::Config, Rc::new(Quiet), options).unwrap_or_else(|e| panic!("{e}"));
    let started = Instant::now();
    let result = rt.load_str(
        "init.lua",
        "while true do pcall(function() while true do end end) end",
    );
    assert!(
        result
            .as_ref()
            .is_err_and(|e| e.to_string().contains("longer than")),
        "{result:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(5));
}
