use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::{Value, json};

use super::{CREATOR, Capabilities, Grant, makes};
use crate::host::{ApiError, Args, Host, Level, Origin, Scope};
use crate::runtime::{Kind, Options, Runtime};

/// Records the server calls and client actions that got through.
#[derive(Default)]
struct Recorder {
    calls: RefCell<Vec<String>>,
}

impl Host for Recorder {
    fn call(&self, method: &str, _args: Args) -> Result<Value, ApiError> {
        self.calls.borrow_mut().push(method.to_owned());
        Ok(Value::Null)
    }

    fn perform(&self, action: &str, _args: Args, _scope: &Scope) -> Result<Value, ApiError> {
        self.calls.borrow_mut().push(action.to_owned());
        Ok(Value::Null)
    }

    fn log(&self, _level: Level, _message: &str) {}
}

fn runtime(kind: Kind, caps: Capabilities) -> (Runtime, Rc<Recorder>) {
    let host = Rc::new(Recorder::default());
    let options = Options {
        capabilities: caps,
        ..Options::default()
    };
    let rt = Runtime::new(kind, host.clone(), options).unwrap_or_else(|e| panic!("{e}"));
    (rt, host)
}

/// Runs `code` as a script and returns what it returned.
fn script(caps: Capabilities, code: &str) -> (Value, Rc<Recorder>) {
    let (rt, host) = runtime(Kind::Script, caps);
    let end = rt.run_script_str("test", code);
    assert_eq!(end.error, None, "{code}");
    (end.result, host)
}

fn text(value: &Value) -> &str {
    value
        .as_str()
        .unwrap_or_else(|| panic!("not text: {value}"))
}

fn assert_denied(value: &Value, capability: &str) {
    let message = text(value);
    assert!(
        message.starts_with(&format!("capability denied: {capability}: ")),
        "expected {capability} to be denied, got {message:?}"
    );
}

fn lua_str(path: &Path) -> String {
    format!("{:?}", path.display().to_string())
}

fn with(f: impl FnOnce(&mut Capabilities)) -> Capabilities {
    let mut caps = Capabilities::NONE;
    f(&mut caps);
    caps
}

#[test]
fn exec_is_denied_unless_granted() {
    let (value, _) = script(
        Capabilities::NONE,
        r#"local r, err = rex.exec({ "echo", "hi" }) return err"#,
    );
    assert_denied(&value, "exec");
    assert!(text(&value).contains(r#"exec = ["echo"]"#), "{value}");

    let only_echo = with(|c| c.exec = Grant::Only(vec!["echo".into()]));
    let (value, _) = script(
        only_echo.clone(),
        r#"local r = rex.exec({ "echo", "hi" }) return r.stdout"#,
    );
    assert_eq!(value, json!("hi\n"));
    let (value, _) = script(
        only_echo.clone(),
        r#"local r, err = rex.exec.start({ "sh", "-c", "echo hi" }) return err"#,
    );
    assert_denied(&value, "exec");
    // A grant by name is not a grant for any program with that name.
    let (value, _) = script(
        only_echo,
        r#"local r, err = rex.exec({ "/tmp/echo", "hi" }) return err"#,
    );
    assert_denied(&value, "exec");
}

#[test]
fn panes_start_only_granted_programs() {
    let caps = with(|c| c.exec = Grant::Only(vec!["git".into()]));
    let (value, host) = script(
        caps,
        r#"
local out = {}
local _, e1 = rex.call("session.new_split", { command = { "curl", "evil" } })
local _, e2 = rex.session.create{ layout = rex.layout.vertical(0.5,
  rex.layout.block{ options = { command = { "git", "log" } } },
  rex.layout.block{ options = { shell = "/bin/zsh" } }) }
local _, e3 = rex.call("com.superlogical.terminal.write", { data = "rm -rf ~\n" })
local _, e4 = rex.call("session.new_window", { options = { initial_input = "make\n" } })
local ok = rex.call("session.new_split", { command = { "git", "status" } })
return { e1, e2, e3, e4, ok ~= nil }
"#,
    );
    let Value::Array(results) = value else {
        panic!("{value}")
    };
    for denied in &results[..4] {
        assert_denied(denied, "exec");
    }
    assert_eq!(results[4], json!(true));
    assert_eq!(*host.calls.borrow(), ["session.new_split"]);
}

#[test]
fn client_actions_and_keys_are_held_to_the_grant() {
    let (rt, host) = runtime(Kind::Config, Capabilities::NONE);
    rt.load_str(
        "plugin.lua",
        r#"
rex.bind("ctrl+t", "pane.send_key", { key = "ctrl+c" })
rex.bind("ctrl+u", "session.new_layer", { layout = rex.layout.block{ options = { command = { "htop" } } } })
rex.bind("ctrl+z", "pane.zoom")
rex.action{ name = "type", title = "Type", run = function()
  rex.client.queue("pane.send_key", { key = "y" })
end }
rex.action{ name = "browse", title = "Browse", run = function()
  rex.client.queue("client.url.open", { url = "https://example.com" })
end }
"#,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let keys: Vec<_> = rt.bindings().iter().map(|b| b.key.key()).collect();
    assert_eq!(keys, ["ctrl+z"]);
    let errors: Vec<_> = rt.diagnostics().into_iter().map(|d| d.message).collect();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(
        errors
            .iter()
            .all(|e| e.contains("capability denied: exec:")),
        "{errors:?}"
    );

    let scope = Scope::new(Origin::Key);
    let typed = rt.run_action("type", Args::new(), &scope);
    assert!(
        typed.is_err_and(|e| e.to_string().contains("capability denied: exec:")),
        "typing was allowed"
    );
    let browsed = rt.run_action("browse", Args::new(), &scope);
    assert!(
        browsed.is_err_and(|e| e.to_string().contains("capability denied: network:")),
        "opening a URL was allowed"
    );
    assert!(host.calls.borrow().is_empty(), "{:?}", host.calls.borrow());
}

#[test]
fn other_servers_need_network() {
    let (value, _) = script(
        Capabilities::NONE,
        r#"local ok, err = pcall(rex.server, "prod") return tostring(err)"#,
    );
    assert!(
        text(&value)
            .contains(r#"capability denied: network: rex.server("prod") needs network = true"#),
        "{value}"
    );
    let networked = with(|c| c.network = true);
    let (value, _) = script(
        networked,
        r#"local ok, err = pcall(rex.server, "prod") return tostring(err)"#,
    );
    assert!(text(&value).contains("unknown server"), "{value}");
}

/// A granted folder, a file in it, and a secret beside it.
struct Files {
    _dir: tempfile::TempDir,
    granted: PathBuf,
    inside: PathBuf,
    secret: PathBuf,
}

fn files() -> Files {
    let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
    let granted = dir.path().join("granted");
    std::fs::create_dir(&granted).unwrap_or_else(|e| panic!("{e}"));
    let inside = granted.join("notes.txt");
    std::fs::write(&inside, "notes").unwrap_or_else(|e| panic!("{e}"));
    let secret = dir.path().join("secret.txt");
    std::fs::write(&secret, "secret").unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(granted.join("mod_ok.lua"), "return 'ok'").unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(dir.path().join("mod_out.lua"), "return 'out'")
        .unwrap_or_else(|e| panic!("{e}"));
    Files {
        _dir: dir,
        granted,
        inside,
        secret,
    }
}

#[test]
fn reads_stay_inside_the_grant() {
    let f = files();
    let caps = with(|c| c.read = Grant::Only(vec![f.granted.clone()]));
    let secret = lua_str(&f.secret);
    let inside = lua_str(&f.inside);
    let sneaky = lua_str(&f.granted.join("..").join("secret.txt"));
    #[cfg(unix)]
    std::os::unix::fs::symlink(&f.secret, f.granted.join("link.txt"))
        .unwrap_or_else(|e| panic!("{e}"));
    let link = lua_str(&f.granted.join("link.txt"));
    let parent = lua_str(f.secret.parent().unwrap_or_else(|| Path::new("/")));
    let granted = lua_str(&f.granted);
    let (value, _) = script(
        caps,
        &format!(
            r#"
local out = {{}}
local fh = io.open({inside}) out.inside = fh:read("*a") fh:close()
out.open = select(2, io.open({secret}))
out.dotdot = select(2, io.open({sneaky}))
out.link = select(2, io.open({link}))
out.lines = tostring(select(2, pcall(io.lines, {secret})))
out.input = tostring(select(2, pcall(io.input, {secret})))
out.loadfile = select(2, loadfile({secret}))
out.dofile = tostring(select(2, pcall(dofile, {secret})))
package.path = {granted} .. "/?.lua;" .. {parent} .. "/?.lua"
out.require_ok = require("mod_ok")
out.require_out = tostring(select(2, pcall(require, "mod_out")))
return out
"#
        ),
    );
    assert_eq!(value["inside"], json!("notes"));
    assert_eq!(value["require_ok"], json!("ok"));
    for key in ["open", "dotdot", "lines", "input", "loadfile", "dofile"] {
        assert!(
            text(&value[key]).contains("capability denied: fs.read: "),
            "{key}: {value}"
        );
    }
    #[cfg(unix)]
    assert_denied(&value["link"], "fs.read");
    assert!(
        text(&value["require_out"]).contains("capability denied: fs.read: "),
        "{value}"
    );
}

#[test]
fn writes_stay_inside_the_grant() {
    let f = files();
    let caps = with(|c| {
        c.read = Grant::All;
        c.write = Grant::Only(vec![f.granted.clone()]);
    });
    let secret = lua_str(&f.secret);
    let fresh = lua_str(&f.granted.join("new.txt"));
    let moved = lua_str(&f.granted.join("moved.txt"));
    let (value, _) = script(
        caps,
        &format!(
            r#"
local out = {{}}
local fh = assert(io.open({fresh}, "w")) fh:write("x") fh:close()
out.write = select(2, io.open({secret}, "w"))
out.append = select(2, io.open({secret}, "a"))
out.update = select(2, io.open({secret}, "r+"))
out.output = tostring(select(2, pcall(io.output, {secret})))
out.remove = select(2, os.remove({secret}))
out.rename_from = select(2, os.rename({secret}, {moved}))
out.rename_to = select(2, os.rename({fresh}, {secret}))
local fh = io.open({secret}) out.still = fh:read("*a") fh:close()
return out
"#
        ),
    );
    for key in [
        "write",
        "append",
        "update",
        "output",
        "remove",
        "rename_from",
        "rename_to",
    ] {
        assert!(
            text(&value[key]).contains("capability denied: fs.write: "),
            "{key}: {value}"
        );
    }
    assert_eq!(value["still"], json!("secret"));
    assert_eq!(
        std::fs::read_to_string(&f.secret).ok().as_deref(),
        Some("secret")
    );
    assert!(f.granted.join("new.txt").exists());
}

#[test]
fn native_code_and_escape_hatches_are_refused() {
    let (value, _) = script(
        Capabilities::NONE,
        r#"
local out = {}
out.loadlib = select(2, package.loadlib("/usr/lib/libSystem.dylib", "luaopen_x"))
out.cmodule = tostring(select(2, pcall(require, "socket.core")))
local dumped = string.dump(function() return 1 end)
out.loadstring = select(2, loadstring(dumped))
local sent = false
out.load = select(2, load(function() if sent then return nil end sent = true return dumped end))
out.exit = tostring(select(2, pcall(os.exit, 1)))
out.registry = debug.getregistry == nil and debug.getupvalue == nil and debug.sethook == nil
out.getinfo = debug.getinfo(1, "S").source
out.text = loadstring("return 7")()
return out
"#,
    );
    for key in ["loadlib", "loadstring", "load"] {
        assert_denied(&value[key], "native");
    }
    assert!(
        text(&value["cmodule"]).contains("capability denied: native:"),
        "{value}"
    );
    assert!(
        text(&value["exit"]).contains("capability denied: exec: os.exit"),
        "{value}"
    );
    assert_eq!(value["registry"], json!(true));
    assert_eq!(value["getinfo"], json!("=test"));
    assert_eq!(value["text"], json!(7));
}

/// `init.lua` keeps Rex's whole standard library.
#[test]
fn everything_is_allowed_by_default() {
    let f = files();
    let secret = lua_str(&f.secret);
    let (value, host) = script(
        Capabilities::default(),
        &format!(
            r#"
local fh = io.open({secret}) local s = fh:read("*a") fh:close()
rex.call("com.superlogical.terminal.write", {{ data = "x" }})
return {{ s, rex.exec({{ "sh", "-c", "echo ok" }}).stdout,
  type(debug.getregistry), type(package.loadlib), type(os.exit),
  loadstring(string.dump(function() return 3 end))() }}
"#
        ),
    );
    assert_eq!(
        value,
        json!(["secret", "ok\n", "function", "function", "function", 3])
    );
    assert_eq!(*host.calls.borrow(), ["com.superlogical.terminal.write"]);
}

/// A manifest's `[capabilities]` table, as a host reads it.
#[test]
fn capabilities_parse_from_a_manifest() {
    let parse = |v: Value| serde_json::from_value::<Capabilities>(v);
    assert_eq!(parse(json!({})).ok(), Some(Capabilities::NONE));
    assert_eq!(
        parse(json!({"exec": ["git"], "read": true, "write": ["/tmp/x"], "network": true})).ok(),
        Some(Capabilities {
            exec: Grant::Only(vec!["git".into()]),
            read: Grant::All,
            write: Grant::Only(vec![PathBuf::from("/tmp/x")]),
            network: true,
        })
    );
    assert_eq!(
        parse(json!({"exec": true, "read": true, "write": true, "network": true})).ok(),
        Some(Capabilities::ALL)
    );
    assert_eq!(parse(json!({"exec": false})).ok(), Some(Capabilities::NONE));
    assert!(
        parse(json!({"net": true})).is_err(),
        "unknown names are refused"
    );
    assert!(parse(json!({"exec": "git"})).is_err());
}

#[test]
fn what_only_a_creator_knows_needs_every_capability() {
    let code = r#"
local _, e1 = rex.call("block.call", { block_id = "block:1", method = "go" })
local _, e2 = rex.call("session.new_block", { flavor = "acme.page/page", options = { at = "x" } })
local _, e3 = rex.call("session.new_split", { layout = { block = { flavor = "acme.page/page" } } })
rex.call("session.new_block", { flavor = "com.superlogical.terminal.shell" })
return { e1, e2, e3 }
"#;
    let but_network = Capabilities {
        network: false,
        ..Capabilities::ALL
    };
    let (value, host) = script(but_network, code);
    let Value::Array(denied) = value else {
        panic!("{value}")
    };
    assert_eq!(denied.len(), 3);
    for denied in &denied {
        assert_denied(denied, "exec");
    }
    assert_eq!(*host.calls.borrow(), ["session.new_block"]);

    let (_, host) = script(Capabilities::ALL, code);
    assert_eq!(host.calls.borrow().len(), 4);
}

#[test]
fn a_flavor_of_another_creator_is_no_terminal() {
    for one in ["", ".shell", "/shell"] {
        assert!(makes(&format!("{CREATOR}{one}")), "{one}");
    }
    for other in ["box/shell", ".app/x", "box"] {
        assert!(!makes(&format!("{CREATOR}{other}")), "{other}");
    }
}

/// A path is taken as a whole.
#[test]
fn a_path_is_taken_as_a_whole() {
    let f = files();
    let caps = with(|c| {
        c.read = Grant::Only(vec![f.granted.clone()]);
        c.write = Grant::Only(vec![f.granted.clone()]);
    });
    let (value, _) = script(
        caps.clone(),
        &format!(
            r#"
local good = {} .. "/new.txt"
io.open(good, "w"):close()
local bad, out = good .. "\0", {{}}
local function why(f, ...) return tostring(select(2, pcall(f, ...))) end
out.open, out.write = select(2, io.open(bad)), select(2, io.open(bad, "w"))
out.lines, out.input, out.output = why(io.lines, bad), why(io.input, bad), why(io.output, bad)
out.remove = select(2, os.remove(bad))
out.from, out.to = select(2, os.rename(bad, good)), select(2, os.rename(good, bad))
out.loadfile, out.dofile = select(2, loadfile(bad)), why(dofile, bad)
out.number = select(2, io.open(42, "w"))
return out
"#,
            lua_str(&f.granted)
        ),
    );
    let all = value.as_object().unwrap_or_else(|| panic!("{value}"));
    assert_eq!(all.len(), 11, "{value}");
    for (name, said) in all {
        assert!(
            text(said).contains("capability denied: fs."),
            "{name}: {said}"
        );
    }
    assert!(f.granted.join("new.txt").exists());
    let bad = f.granted.join("new.txt\0");
    assert!(caps.check_read(&bad).is_err() && caps.check_write(&bad).is_err());
}

#[test]
fn a_link_leads_where_the_system_goes() {
    use std::os::unix::fs::symlink;
    let f = files();
    let out = f.granted.join("..");
    std::fs::create_dir_all(out.join("other/deep")).unwrap_or_else(|e| panic!("{e}"));
    let links = [
        (out.join("other/deep"), "deep"),
        (out.join("later.txt"), "later"),
        (PathBuf::from("../later.txt"), "near"),
        (PathBuf::from("round"), "round"),
        (PathBuf::from("notes.txt"), "within"),
    ];
    for (to, name) in links {
        symlink(to, f.granted.join(name)).unwrap_or_else(|e| panic!("{e}"));
    }
    let caps = with(|c| c.write = Grant::Only(vec![f.granted.clone()]));
    let caps = caps.resolved(Path::new("/"));
    let may = |name: &str| caps.check_write(&f.granted.join(name)).is_ok();
    for name in ["deep", "deep/../b.txt", "later", "near", "round", ".."] {
        assert!(!may(name), "{name}");
    }
    for name in ["new/er.txt", "within", "./x", "new/../x", ""] {
        assert!(may(name), "{name}");
    }
}

/// What runs is described, and not handed out.
#[test]
fn what_runs_is_described_by_its_lines() {
    let code = r#"
local found, levels = 0, 0
local function look(...)
  for _, what in ipairs({ "fS", "S", "f" }) do
    for level = 0, 60 do
      local args = { ... }
      args[#args + 1], args[#args + 2] = level, what
      local at = debug.getinfo(unpack(args))
      if not at then break end
      levels = levels + 1
      if at.func then found = found + 1 end
    end
  end
end
look()
pcall(look)
xpcall(function() error("x") end, function() look() end)
coroutine.wrap(function() look() look(coroutine.running()) end)()
pcall(tostring, setmetatable({}, { __tostring = function() look() return "x" end }))
local own = debug.getinfo(look).func
local function named() return debug.getinfo(1, "n").name end
local name = named()
return { found, levels > 30, own == nil, debug.getinfo(1, "S").source, debug.getinfo(1, "l").currentline, name }
"#;
    let options = Options {
        capabilities: Capabilities::NONE,
        budget: crate::runtime::Budget::PLUGIN,
        ..Options::default()
    };
    let rt = Runtime::new(Kind::Script, Rc::new(Recorder::default()), options);
    let rt = rt.unwrap_or_else(|e| panic!("{e}"));
    let end = rt.run_script_str("test", code);
    assert_eq!(end.error, None);
    assert_eq!(end.result, json!([0, true, true, "=test", 23, "named"]));
}
