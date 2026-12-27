//! `phux mcp` on a 2.0 server, as an agent speaks to it.

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};

use serde_json::{Value, json};

use crate::agent_start::plugin;
use crate::box_there::Any;
use crate::cli;
use crate::page::{set_chrome, site};
use crate::server::{SOON, Server, built, until};

pub struct Mcp {
    child: Child,
    input: ChildStdin,
    said: Receiver<Value>,
    asked: u64,
    /// The tools, as `tools/list` gives them.
    tools: Vec<Value>,
}

impl Drop for Mcp {
    fn drop(&mut self) {
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

impl Mcp {
    fn on(server: &Server) -> Self {
        Self::at(server.home.path(), &server.socket())
    }

    pub fn at(home: &Path, socket: &Path) -> Self {
        let mut child = Command::new(built("phux"))
            .arg("mcp")
            .env_clear()
            .env("HOME", home)
            .env("PATH", "/usr/bin:/bin:/run/current-system/sw/bin")
            .env("SHELL", "/bin/sh")
            .env("PHUX_SOCKET", socket)
            .env("PHUX_SSH", home.join("ssh"))
            .current_dir(home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let (says, said) = channel();
        std::thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                let message = serde_json::from_str(&line).expect("each line is a message");
                if says.send(message).is_err() {
                    break;
                }
            }
        });
        let mut mcp = Self {
            child,
            input,
            said,
            asked: 0,
            tools: Vec::new(),
        };
        mcp.ask("initialize", &json!({ "protocolVersion": "2025-06-18" }));
        let mut listed = mcp.ask("tools/list", &json!({}));
        mcp.tools = serde_json::from_value(listed["tools"].take()).unwrap();
        mcp
    }

    #[track_caller]
    fn ask(&mut self, method: &str, params: &Value) -> Value {
        self.asked += 1;
        let message =
            json!({ "jsonrpc": "2.0", "id": self.asked, "method": method, "params": params });
        writeln!(self.input, "{message}").unwrap();
        let mut answer = self.said.recv_timeout(SOON).expect(method);
        assert_eq!(answer["id"], self.asked, "{answer}");
        assert_eq!(answer.get("error"), None, "{answer}");
        answer["result"].take()
    }

    #[track_caller]
    fn call(&mut self, tool: &str, arguments: &Value) -> (bool, Value) {
        let mut result = self.ask(
            "tools/call",
            &json!({ "name": tool, "arguments": arguments }),
        );
        let failed = result["isError"] == true;
        (failed, result["structuredContent"].take())
    }

    /// What `tool` gives, which is as the tool says it is: a client may refuse
    /// anything else.
    #[track_caller]
    pub fn does(&mut self, tool: &str, arguments: &Value) -> Value {
        let (failed, document) = self.call(tool, arguments);
        assert!(!failed, "{tool} {arguments}: {document}");
        let listed = self.tools.iter().find(|listed| listed["name"] == tool);
        if let Some(says) = listed.unwrap().get("outputSchema") {
            let wrong: Vec<_> = jsonschema::validator_for(says)
                .unwrap()
                .iter_errors(&document)
                .map(|why| why.to_string())
                .collect();
            assert!(wrong.is_empty(), "{tool}: {wrong:?}: {document}");
        }
        document
    }

    /// The code and the words that `tool` refuses with.
    #[track_caller]
    fn refuses(&mut self, tool: &str, arguments: &Value) -> (String, String) {
        let (failed, document) = self.call(tool, arguments);
        assert!(failed, "{tool} {arguments}: {document}");
        let word = |key: &str| document["error"][key].as_str().map(str::to_owned);
        (word("code").unwrap(), word("message").unwrap())
    }
}

/// A session `work` with a plain shell in it, made by the tool.
fn shell(mcp: &mut Mcp) -> String {
    let made = mcp.does(
        "phux_new",
        &json!({ "name": "work", "command": ["/bin/sh"] }),
    );
    assert_eq!(made["session"], "work");
    made["resource_id"].as_str().unwrap().to_owned()
}

#[test]
fn a_tool_gives_what_its_verb_does() {
    let server = Server::new();
    let mut mcp = Mcp::on(&server);
    let at = shell(&mut mcp);
    let beside = json!({ "target": at, "split": "vertical", "command": ["cat"] });
    let beside = mcp.does("phux_spawn", &beside);
    let beside = beside["resource_id"].as_str().unwrap();
    assert_ne!(beside, at);
    until("it is known what runs there", || {
        let listed = cli::phux(&server, &["ls", "--json"]).json();
        (!listed.to_string().contains(r#""program":null"#)).then_some(())
    });
    for (tool, arguments, verb) in [
        ("phux_ls", json!({}), &["ls"][..]),
        ("phux_whoami", json!({}), &["whoami"]),
        ("phux_approvals", json!({}), &["approvals"]),
        ("phux_agent_list", json!({}), &["agent", "list"]),
        (
            "phux_resource_methods",
            json!({ "target": beside }),
            &["resource", "methods", beside],
        ),
    ] {
        let given = mcp.does(tool, &arguments);
        let mut printed = cli::phux(&server, &[verb, &["--json"]].concat()).json();
        if let Some(id) = given.get("resource_id") {
            printed["resource_id"] = id.clone();
        }
        assert_eq!(given, printed, "{tool}");
    }
    // A client may refuse a result that is not what the tool says of it.
    for (tool, says) in [("phux_ls", false), ("phux_mail_read", true)] {
        let listed = mcp.tools.iter().find(|listed| listed["name"] == tool);
        assert_eq!(
            listed.unwrap().get("outputSchema").is_some(),
            says,
            "{tool}"
        );
    }
}

#[test]
fn keys_go_in_and_the_screen_comes_back() {
    let server = Server::new();
    let mut mcp = Mcp::on(&server);
    let at = shell(&mut mcp);
    let keys = json!({ "resource_id": at, "keys": ["echo rea''dy", "Enter"] });
    let sent = mcp.does("phux_send_keys", &keys);
    assert_eq!(sent["resource_id"], *at);
    let until = json!({ "target": at, "until": "ready", "timeout_secs": 20 });
    assert_eq!(mcp.does("phux_wait", &until)["outcome"], "met");
    let screen = mcp.does("phux_snapshot", &json!({ "target": at, "tail": 5 }));
    assert!(screen["lines"].to_string().contains("ready"), "{screen}");
    let ran = json!({ "target": at, "command": "(exit 3)", "timeout_secs": 20 });
    assert_eq!(mcp.does("phux_run", &ran)["exit_code"], 3);

    // It is over before it is met, and that is an answer.
    let never = json!({ "target": at, "until": "-never", "timeout_secs": 1 });
    assert_eq!(mcp.does("phux_wait", &never)["outcome"], "timed_out");
    // Still for 100 ms, which would never be were they seconds.
    let still = json!({ "target": at, "idle_ms": 100, "timeout_secs": 20 });
    assert_eq!(mcp.does("phux_wait", &still)["outcome"], "met");
    // A word that begins with `-` is what is meant, and no flag.
    mcp.does(
        "phux_paste",
        &json!({ "target": at, "text": "--help", "submit": false }),
    );
    let pasted = json!({ "target": at, "until": "--help", "timeout_secs": 20 });
    assert_eq!(mcp.does("phux_wait", &pasted)["outcome"], "met");
}

/// It is more than one argument of a command line may hold.
#[test]
fn a_long_text_is_pasted_whole() {
    let server = Server::new();
    let mut mcp = Mcp::on(&server);
    let reads = "stty raw -echo; echo up; head -c 200000 | wc -c; exec sleep 60";
    let long = json!({ "name": "long", "command": ["/bin/sh", "-c", reads] });
    let long = mcp.does("phux_new", &long);
    let long = &long["resource_id"];
    let up = json!({ "target": long, "until": "up", "timeout_secs": 20 });
    assert_eq!(mcp.does("phux_wait", &up)["outcome"], "met");
    let text = "x".repeat(200_000);
    mcp.does("phux_paste", &json!({ "target": long, "text": text }));
    let all = json!({ "target": long, "until": "200000", "timeout_secs": 20 });
    assert_eq!(mcp.does("phux_wait", &all)["outcome"], "met");
}

#[test]
fn what_is_changed_is_changed() {
    let server = Server::new();
    let mut mcp = Mcp::on(&server);
    let at = shell(&mut mcp);
    let tags = json!({ "action": "add", "target": at, "tags": ["demo"] });
    mcp.does("phux_tag", &tags);
    let listed = mcp.does("phux_tag", &json!({ "action": "ls", "target": "#demo" }));
    assert!(listed.to_string().contains("demo"), "{listed}");
    mcp.does(
        "phux_rename",
        &json!({ "session": "work", "new_name": "home" }),
    );
    let asks = json!({ "target": at, "id": "q1", "question": "Go on?", "suggestions": ["yes"] });
    mcp.does("phux_ask", &asks);
    let named = json!({ "target": at, "name": "ann" });
    mcp.does("phux_agent_set", &named);

    let (code, _) = mcp.refuses("phux_kill", &json!({ "target": "home" }));
    assert_eq!(code, "confirmation_required");
    let key = "0123456789abcdef0123456789abcdef";
    let kill = json!({ "target": "home", "confirm": true, "idempotency_key": key });
    mcp.does("phux_kill", &kill);
    let left = cli::phux(&server, &["ls", "--json"]).json();
    let mut sessions = left["sessions"].as_array().unwrap().iter();
    assert!(sessions.all(|session| session["name"] != "home"), "{left}");
}

#[test]
fn a_watch_gives_the_events_that_came() {
    let server = Server::new();
    let mut mcp = Mcp::on(&server);
    let at = shell(&mut mcp);
    let none = mcp.does("phux_watch", &json!({ "target": at, "timeout_secs": 1 }));
    assert_eq!(none["events"].as_array().map(Vec::len), Some(0), "{none}");
    let exits = json!({ "target": at, "keys": ["sleep 2; exit", "Enter"] });
    mcp.does("phux_send_keys", &exits);
    let ended = json!({ "target": at, "max_events": 1, "timeout_secs": 20 });
    let ended = mcp.does("phux_watch", &ended);
    assert_eq!(ended["count"], 1, "{ended}");
}

/// Each says itself what it does not do, in a sentence that names it.
#[test]
fn a_refusal_says_what_and_why() {
    let server = Server::new();
    let mut mcp = Mcp::on(&server);
    let verb = cli::phux(&server, &["snapshot", "--json", "@99"]).refusal();
    let (code, _) = mcp.refuses("phux_snapshot", &json!({ "target": "@99" }));
    assert_eq!(code, verb.0);
    let (code, words) = mcp.refuses("phux_documents", &json!({}));
    assert_eq!(code, "unsupported_server", "{words}");
    assert!(words.contains("2.0 server yet"), "{words}");
}

/// An agent may type a password, and everybody can read `ps`.
#[cfg(target_os = "linux")]
#[test]
fn nobody_sees_the_words_of_a_tool_in_the_list_of_programs() {
    let server = Server::new();
    let at = shell(&mut Mcp::on(&server));
    for (tool, arguments) in [
        ("phux_wait", json!({ "target": at, "until": "a_secret" })),
        (
            "phux_run",
            json!({ "target": at, "command": "read a_secret" }),
        ),
    ] {
        let mut mcp = Mcp::on(&server);
        let call = json!({ "name": tool, "arguments": arguments });
        let message = json!({ "jsonrpc": "2.0", "id": 0, "method": "tools/call", "params": call });
        writeln!(mcp.input, "{message}").unwrap();
        let verb = until("the verb", || started_by(mcp.child.id()));
        assert!(!verb.contains("a_secret"), "{verb}");
    }
}

/// The command line of the verb that `parent` started.
#[cfg(target_os = "linux")]
fn started_by(parent: u32) -> Option<String> {
    let parent = format!("PPid:\t{parent}\n");
    let mut programs = std::fs::read_dir("/proc").unwrap().flatten();
    let line = programs.find_map(|entry| {
        let status = std::fs::read_to_string(entry.path().join("status")).ok()?;
        let line = std::fs::read_to_string(entry.path().join("cmdline")).ok()?;
        status.contains(&parent).then_some(line)
    })?;
    // Until it is `phux` it is a copy of its parent, and then has no line yet.
    (!line.is_empty() && !line.ends_with("mcp\0")).then_some(line)
}

/// The number in the answer is one of the other computer, and says so.
#[test]
fn a_tool_reaches_another_computer() {
    let near = Any::start(2);
    let far = Any::start(2);
    near.adds(&far);
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    let mut mcp = Mcp::at(near.home(), &near.socket());
    let keys = json!({ "target": "box/@1", "keys": ["typed", "Enter"] });
    let sent = mcp.does("phux_send_keys", &keys);
    assert_eq!(sent["resource_id"], "box/@1");
    assert_eq!(sent["computer"], "box");
    let typed = json!({ "target": "box/@1", "until": "typed", "timeout_secs": 20 });
    assert_eq!(mcp.does("phux_wait", &typed)["outcome"], "met");
    let read = mcp.does("phux_snapshot", &json!({ "target": "box/work" }));
    assert_eq!(read.get("resource_id"), None, "{read}");
}

/// An agent opens a page, fills in what is there, and looks at it.
#[test]
#[ignore = "needs a browser, named by CHROME"]
fn a_page_is_used_by_its_tools() {
    let server = Server::new();
    set_chrome(server.home.path());
    let mut mcp = Mcp::on(&server);
    shell(&mut mcp);
    let open = json!({ "name": "chrome", "url": format!("{}one", site()) });
    let opened = mcp.does("phux_app_open", &open);
    let page = format!("@{}", opened["terminal_id"]);
    let shows = |mcp: &mut Mcp, what: &str| {
        let until = json!({ "target": page, "until": what, "timeout_secs": 20 });
        let tree = mcp.does("phux_tree_wait", &until);
        assert_eq!(tree["outcome"], "matched", "{tree}");
    };
    shows(&mut mcp, "textbox");
    mcp.does(
        "phux_document_click",
        &json!({ "target": page, "x": 20, "y": 20 }),
    );
    mcp.does(
        "phux_document_type",
        &json!({ "target": page, "text": "by an agent" }),
    );
    shows(&mut mcp, "by an agent at 0");
    mcp.does(
        "phux_document_scroll",
        &json!({ "target": page, "dx": 0, "dy": 70 }),
    );
    shows(&mut mcp, "by an agent at 70");
    let picture = mcp.does("phux_surface_snapshot", &json!({ "target": page }));
    assert_eq!(picture["format"], "png", "{picture}");
    let never = json!({ "target": page, "until": "no such words", "timeout_secs": 1 });
    assert_eq!(mcp.does("phux_tree_wait", &never)["outcome"], "timed_out");
}

/// An agent opens its helpers beside itself, whatever is in front elsewhere.
#[test]
fn what_an_agent_opens_is_in_its_own_session() {
    let server = Server::new();
    let there = server.home.path().join("there");
    std::fs::create_dir(&there).unwrap();
    let there = there.canonicalize().unwrap();
    let there = there.to_str().unwrap();
    let new = ["new", "--json", "-s", "one", "-c", there, "--", "/bin/sh"];
    let own = format!("@{}", cli::phux(&server, &new).json()["terminal_id"]);
    cli::with(&server, "two", &["cat"]);
    let hello = json!({ "protocolVersion": "2025-06-18" });
    let spawn = json!({ "name": "phux_spawn", "arguments": { "command": ["cat"] } });
    let asks = [("initialize", hello), ("tools/call", spawn)].map(|(method, params)| {
        json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string()
    });
    std::fs::write(server.home.path().join("asks"), asks.join("\n") + "\n").unwrap();
    let line = format!("cat ~/asks - | {} mcp", built("phux").display());
    cli::phux(&server, &["send-keys", &own, &line, "Enter"]).ok();
    let opened = until("another block there", || {
        let listed = cli::phux(&server, &["ls", "--json", "one"]).json();
        let blocks = listed["blocks"].as_array()?.clone();
        let own = blocks.iter().find(|block| block["at"] == *own)?["id"].clone();
        let other = blocks.into_iter().find(|block| block["id"] != own)?;
        Some((own, other))
    });
    let (own, other) = opened;
    assert_eq!(other["started_by"]["block"]["block"], own, "{other}");
    assert_eq!(other["directory"], there, "{other}");
}

/// Two agents hand a file over, and neither writes over the other.
#[test]
fn agents_work_in_a_share() {
    let server = Server::new();
    let mut mcp = Mcp::on(&server);
    let folder = server.home.path().join("notes");
    let create = ["share", "create", folder.to_str().unwrap()];
    cli::phux(&server, &create).ok();
    let write = |more: Value| {
        let mut args = json!({ "name": "notes", "path": "a.md" });
        for (key, value) in more.as_object().unwrap() {
            args[key] = value.clone();
        }
        args
    };
    let new = json!({ "text": "-one\ntwo\n", "if_absent": true });
    let first = mcp.does("phux_share_write", &write(new.clone()));
    mcp.refuses("phux_share_write", &write(new));
    let file = json!({ "name": "notes", "path": "a.md" });
    let read = mcp.does("phux_share_read", &file);
    assert_eq!(read["text"], "-one\ntwo\n");
    assert_eq!(read["version"], first["version"]);
    let edit = json!({ "old": "two", "new": "2", "base": first["version"] });
    mcp.does("phux_share_edit", &write(edit.clone()));
    mcp.refuses("phux_share_edit", &write(edit));
    let late = json!({ "text": "mine", "base": first["version"] });
    mcp.refuses("phux_share_write", &write(late));
    let found = mcp.does(
        "phux_share_grep",
        &json!({ "name": "notes", "pattern": "^2" }),
    );
    assert_eq!(found["hits"][0]["line"], 2);
    let listed = mcp.does("phux_share_ls", &json!({ "name": "notes" }));
    assert_eq!(listed["entries"][0]["name"], "a.md");
    mcp.does("phux_share_rm", &file);
    let changes = mcp.does("phux_share_changes", &json!({ "name": "notes" }));
    let changes = changes["changes"].as_array().unwrap();
    let what: Vec<_> = changes.iter().map(|one| one["what"].as_str()).collect();
    assert_eq!(what, ["created", "written", "removed"].map(Some));
}

/// Every tool about agents, and each answer is as its schema says.
#[test]
fn an_agent_is_started_asked_and_heard_with_the_tools() {
    let server = Server::new();
    plugin(&server);
    // It takes each key, and goes on.
    let template = server.home.path().join("plugin/integrations/fake.toml");
    let was = std::fs::read_to_string(&template).unwrap();
    std::fs::write(&template, was.replace("read line", "stty -icanon; cat")).unwrap();
    let mut mcp = Mcp::on(&server);
    let at = shell(&mut mcp);
    let mut tried = std::collections::BTreeSet::new();
    let mut does = |tool: &str, more: Value| {
        let mut arguments = json!({ "target": at });
        arguments
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        tried.insert(tool.to_owned());
        mcp.does(tool, &arguments)
    };
    let start = json!({ "name": "helper", "kind": "claude", "force": true });
    assert_eq!(does("phux_agent_start", start)["ready"], true);
    let shown = does("phux_agent_show", json!({}));
    assert_eq!(shown["agents"][0]["terminal"], *at);
    does("phux_agent_explain", json!({}));
    does("phux_agent_set", json!({ "name": "critic" }));
    // Only a change after it has begun ends it.
    let waited = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for word in ["working", "done"].iter().cycle().take(999) {
                if waited.load(Ordering::SeqCst) {
                    break;
                }
                cli::phux(&server, &["agent", "report-state", &at, word]).ok();
            }
        });
        let done = json!({ "until": ["done"], "timeout_secs": 20 });
        let done = does("phux_agent_wait", done);
        waited.store(true, Ordering::SeqCst);
        assert_eq!(done["satisfied"], true, "{done}");
    });
    let never = json!({ "until": ["blocked"], "timeout_secs": 1 });
    assert_eq!(does("phux_agent_wait", never)["satisfied"], false);

    let session = json!({ "provider": "claude", "native_id": "abc" });
    does("phux_agent_session_open", session);
    let says = json!({ "type": "prompt", "data": { "text": "go" } });
    does("phux_agent_emit", says);
    let asks = json!({ "id": "q", "question": "Go?", "suggestions": ["yes"] });
    does("phux_ask", asks);
    let asked = does("phux_agent_questions", json!({}));
    assert_eq!(asked["questions"][0]["question"], "Go?");
    does("phux_agent_answer", json!({ "id": "q", "choice": 1 }));
    let log = does("phux_agent_log", json!({}));
    assert_eq!(log["records"][0]["type"], "prompt");
    does("phux_agent_session_close", json!({}));

    does("phux_agent_send_keys", json!({ "keys": ["x"] }));
    let prompt = json!({ "text": "hi", "timeout_secs": 1 });
    does("phux_agent_prompt", prompt);
    does("phux_agent_clear", json!({}));
    mcp.does("phux_agent_list", &json!({}));
    let names = mcp.tools.iter().filter_map(|tool| tool["name"].as_str());
    let left = names.filter(|name| name.starts_with("phux_agent_") && !tried.contains(*name));
    assert_eq!(left.collect::<Vec<_>>(), ["phux_agent_list"]);
}
