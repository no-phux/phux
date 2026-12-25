//! Which processes phux takes for a pane's own. Every process a pane starts
//! inherits its `PHUX_TERMINAL_ID`; only one still running in that pane
//! speaks as it.

use crate::common;

use common::InPane;
use serde_json::Value;

const USER: &str = "pane-owner";

/// Runs its arguments the way a daemon does: its own session, its parent
/// gone. This is how Pi Roam's server left the pane that started it.
const DAEMONIZE: &str = "import os, sys
if os.fork(): os._exit(0)
os.setsid()
if os.fork(): os._exit(0)
while os.getppid() != 1 and sys.platform == 'darwin': pass
os.execvp(sys.argv[1], sys.argv[1:])
";
/// Runs its arguments in a new session under a living parent, as an agent
/// starts its tools.
const NEW_SESSION: &str = "import subprocess, sys
sys.exit(subprocess.run(sys.argv[1:], start_new_session=True).returncode)
";

/// A server whose seed pane, `@1`, serves the [`InPane`].
fn server_and_pane(tag: &str) -> (common::ServerGuard, InPane) {
    let pane = InPane::new();
    std::fs::write(pane.dir().join("daemonize.py"), DAEMONIZE).unwrap();
    std::fs::write(pane.dir().join("new_session.py"), NEW_SESSION).unwrap();
    let server = common::ServerGuard::builder(tag)
        .isolated_home()
        .env("USER", USER)
        .seed_command(format!("exec {}", pane.argv().join(" ")))
        .start();
    (server, pane)
}

fn phux() -> String {
    let phux = crate::runner::phux_bin();
    assert!(!phux.contains([' ', '\'']), "used unquoted: {phux}");
    phux.to_owned()
}

fn from(sent: &common::Recorded) -> Value {
    sent.json()["mail"]["from"].clone()
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_detached_process_does_not_speak_as_the_pane_it_left() {
    let (server, pane) = server_and_pane("own-pane");
    let phux = phux();
    let hello = format!("{phux} mail send @7 -t self -m hi --json");
    let started = pane.run(&format!(
        "cd '{dir}'\n\
         ./record child {hello}\n\
         python3 new_session.py ./record new-session {hello}\n\
         ( ./record background {hello} & )\n\
         python3 daemonize.py ./record daemon {hello}\n\
         PHUX_AGENT_ADDRESS=@1 python3 daemonize.py ./record addressed {hello}\n\
         python3 daemonize.py ./record flagged {hello} --as @1\n",
        dir = pane.dir().display()
    ));
    assert_eq!(started.status, 0, "{started:?}");
    // Still the pane's: a child, one in its own session under a living
    // parent, and a background job whose parent exited. An address given on
    // purpose is not second-guessed.
    for name in ["child", "new-session", "background", "addressed", "flagged"] {
        let mail = pane.recorded(name);
        assert_eq!(from(&mail), "@1", "{name}");
        assert_eq!(mail.err, "", "{name}");
    }
    // Detached for good: it only inherited the variable.
    let mail = pane.recorded("daemon");
    assert_eq!(from(&mail), USER);
    for part in ["@1", "PHUX_TERMINAL_ID", "PHUX_AGENT_ADDRESS"] {
        assert!(mail.err.contains(part), "{part} not in: {}", mail.err);
    }
    // The upgraded server keeps the pane's process, so it is still the pane.
    server.upgrade();
    assert_eq!(from(&pane.run(&hello)), "@1");
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_detached_process_takes_no_mail_and_targets_no_pane_by_default() {
    let (server, pane) = server_and_pane("own-pane-detached");
    let phux = phux();
    let to_person = [
        "mail", "send", USER, "@1", "-t", "t", "-m", "private", "--json",
    ];
    assert_eq!(pane.phux(&to_person).status, 0);
    let detached = |name: &str, args: &str| {
        let line = format!(
            "cd '{}'\npython3 daemonize.py ./record {name} {phux} {args}",
            pane.dir().display()
        );
        assert_eq!(pane.run(&line).status, 0);
        pane.recorded(name)
    };
    // Neither the pane's mail nor the person's.
    let wait = detached("wait", "mail wait --timeout 0 --json");
    assert_eq!(wait.status, 2, "{wait:?}");
    assert!(wait.err.contains("--as"), "{wait:?}");
    let id = "0123456789abcdef0123456789abcdef";
    for (name, args) in [
        ("read", "mail read --json".to_owned()),
        ("read-all", "mail read --all --peek --json".to_owned()),
        ("ack", format!("mail ack {id} --json")),
        ("release", format!("mail release {id} --json")),
        ("settle", format!("mail settle {id} --json")),
        ("claim", "claim take /work/a --json".to_owned()),
        ("renew", "claim renew 1 --json".to_owned()),
        ("claim-release", "claim release 1 --json".to_owned()),
    ] {
        let refused = detached(name, &args);
        assert_eq!(refused.status, 2, "{name}: {refused:?}");
        assert!(refused.err.contains("--as"), "{name}: {refused:?}");
        assert!(!refused.err.contains("private"), "{name}: {refused:?}");
    }
    let named = detached(
        "read-named",
        &format!("mail read --peek --as {USER} --json"),
    );
    assert_eq!(named.json()["mail"][0]["body"], "private", "still unread");
    let hook = detached("hook", "mail hook-context --event session-start");
    let context = hook.json()["hookSpecificOutput"]["additionalContext"].to_string();
    assert!(context.contains("Mail is off"), "{context}");
    assert!(!context.contains("private"), "{context}");
    let quiet = detached("quiet", "mail hook-context --event stop");
    assert_eq!((quiet.status, quiet.out.as_str()), (0, ""), "{quiet:?}");

    let who = detached("who", "whoami --json").json();
    assert!(who["pane"].is_null(), "{who}");
    assert!(
        who["pane_problem"].as_str().unwrap().contains("@1"),
        "{who}"
    );
    for (name, args) in [
        ("show", "resource show --json"),
        ("notify", "notify hello --json"),
        ("ask", "ask . Deploy? --json"),
        ("link", "pane link --json"),
        ("agent-set", "agent set . --name x --json"),
        ("agent-clear", "agent clear --json"),
        ("agent-show", "agent show --json"),
    ] {
        let refused = detached(name, args);
        assert_eq!(refused.status, 2, "{name}: {refused:?}");
        assert!(
            refused.err.contains("PHUX_TERMINAL_ID"),
            "{name}: {refused:?}"
        );
    }
    // Naming the pane works from anywhere, and says nothing.
    let named = detached("named", "resource show @1 --json");
    assert_eq!(named.json()["resource"], "@1", "{named:?}");
    assert_eq!(named.err, "");

    // In the pane: its own mail, and itself by default.
    let took = pane
        .phux(&["mail", "wait", "--timeout", "0", "--json"])
        .json();
    assert_eq!(
        (&took["reader"], took["mail"].as_array().unwrap().len()),
        (&"@1".into(), 1)
    );
    drop(server);
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_process_in_the_pane_is_the_pane_by_default() {
    let (_server, pane) = server_and_pane("own-pane-inside");
    let who = pane.phux(&["whoami", "--json"]).json();
    assert_eq!(who["pane"], "@1", "{who}");
    assert_eq!(
        who["peer_pane"], "@1",
        "the server sees it there too: {who}"
    );
    assert!(who["pane_problem"].is_null(), "{who}");
    assert_eq!(
        pane.phux(&["resource", "show", "--json"]).json()["resource"],
        "@1"
    );
}

/// A server hook's `PHUX_TERMINAL_ID` is the pane its event is about, not
/// where it runs: what it acts on, never who it speaks as.
#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_hook_acts_on_its_events_pane_but_does_not_speak_as_it() {
    let pane = InPane::new();
    let (record, phux) = (pane.record().display().to_string(), phux());
    let builder = common::ServerGuard::builder("own-pane-hook")
        .isolated_home()
        .env("USER", USER);
    let config = builder.home().root().join("config/phux");
    std::fs::create_dir_all(&config).unwrap();
    let command = format!(
        "{record} target-$PHUX_TERMINAL_ID {phux} notify --pane \"@$PHUX_TERMINAL_ID\" --json hello; \
         {record} mail-$PHUX_TERMINAL_ID {phux} mail send @7 -t hook -m hi --json; \
         {record} default-$PHUX_TERMINAL_ID {phux} notify hello --json"
    );
    std::fs::write(
        config.join("config.toml"),
        format!(
            "[[hooks.after-new-pane]]\n\
             when = {{ terminal-id = \"*\" }}\n\
             action = {{ kind = \"run\", command = '''{command}''' }}\n"
        ),
    )
    .unwrap();
    let server = builder.start();
    let argv = ["spawn", "--json", "--", "sleep", "600"];
    let out = common::Out::of(&mut server.cmd_global(&argv)).json();
    let spawned = out["terminal_id"].to_string();
    let noted = pane.recorded(&format!("target-{spawned}"));
    assert_eq!(noted.status, 0, "{noted:?}");
    assert!(noted.out.contains(&format!("@{spawned}")), "{noted:?}");
    let sent = pane.recorded(&format!("mail-{spawned}"));
    assert_eq!(from(&sent), USER);
    assert!(sent.err.contains("hook"), "{sent:?}");
    // With no target it still means its event's pane, as it always has.
    let noted = pane.recorded(&format!("default-{spawned}"));
    assert_eq!(noted.status, 0, "{noted:?}");
    assert!(noted.out.contains(&format!("@{spawned}")), "{noted:?}");
}

/// A tmux server is a daemon, so nothing in it descends from the pane. The
/// tmux client does, and stands for what it shows.
#[test]
#[ignore = "spawns a real phux server and tmux; run via `just e2e`."]
fn a_process_in_tmux_in_the_pane_speaks_as_the_pane_while_it_is_shown() {
    if std::process::Command::new("tmux")
        .arg("-V")
        .output()
        .is_err()
    {
        return;
    }
    let (_server, pane) = server_and_pane("own-pane-tmux");
    let send = format!("{} mail send @7 -t self -m hi --json", phux());
    let tmux = format!(
        "env -u TMUX tmux -S '{}/tmux' -f /dev/null",
        pane.dir().display()
    );
    let started = pane.run(&format!(
        "cd '{dir}'\n\
         tty=/dev/$(ps -o tty= -p $$ | tr -d ' ')\n\
         TERM=xterm-256color {tmux} new-session './record shown {send}; \
             python3 daemonize.py ./record left {send}; while [ ! -e left.status ]; do sleep 0.1; done' \
             <$tty >$tty\n\
         {tmux} new-session -d './record hidden {send}; sleep 600'\n",
        dir = pane.dir().display()
    ));
    assert_eq!(started.status, 0, "{started:?}");
    let (shown, left, hidden) = (
        pane.recorded("shown"),
        pane.recorded("left"),
        pane.recorded("hidden"),
    );
    pane.run(&format!("{tmux} kill-server"));
    assert_eq!(from(&shown), "@1", "{shown:?}");
    assert_eq!(from(&left), USER, "a daemon left tmux too");
    assert_eq!(from(&hidden), USER, "no client shows it");
}

/// Codex and Claude Code may run a shell in a sandbox with process ids of
/// its own. It cannot see the pane's process; the server sees it.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_shell_with_its_own_process_ids_is_still_in_the_pane() {
    const SANDBOX: &str = "unshare --user --map-current-user --pid --fork --mount-proc";
    let (_server, pane) = server_and_pane("own-pane-sandbox");
    let allowed = pane.run(&format!("{SANDBOX} true"));
    if allowed.status != 0 {
        // A runner may forbid user namespaces. The unit tests hold the rule.
        return;
    }
    let phux = phux();
    // Started here, so the keeper outlives the sandboxes.
    assert_eq!(pane.phux(&["claim", "list"]).status, 0);
    let who = pane.run(&format!("{SANDBOX} {phux} whoami --json")).json();
    assert_eq!(who["pane"], "@1", "{who}");
    let taken = pane.run(&format!("{SANDBOX} {phux} claim take /work/a --json"));
    assert_eq!(taken.json()["holder"], "@1");
    assert_eq!(taken.err, "");
    // A detached service's sandboxed shell is still not the pane's.
    let started = pane.run(&format!(
        "cd '{}'\npython3 daemonize.py ./record left {SANDBOX} {phux} claim take /work/b --json",
        pane.dir().display()
    ));
    assert_eq!(started.status, 0, "{started:?}");
    let left = pane.recorded("left");
    assert_eq!(left.status, 2, "{left:?}");
}

/// A person looks at another pane. `.` and no target still name the pane the
/// program runs in, and `show` reads back what `set` wrote.
#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn an_agent_declares_its_own_pane_and_not_the_one_in_view() {
    let pane = InPane::new();
    let server = common::ServerGuard::start("own-pane-agent");
    let argv = pane.argv();
    let mut spawn = vec!["spawn", "--json", "--"];
    spawn.extend(argv.iter().map(String::as_str));
    let (code, out, stderr) = server.run(&spawn);
    assert_eq!(code, 0, "{stderr}");
    let own = pane.phux(&["whoami", "--json"]).json()["pane"].clone();
    let shown = |out: &str| -> Value { serde_json::from_str(out).unwrap() };

    // From outside every pane `.` is the one in view, which is another.
    assert_eq!(server.run(&["agent", "set", "--name", "other"]).0, 0);
    let in_view = shown(&server.run(&["agent", "show", ".", "--json"]).1);
    assert_ne!(in_view["agents"][0]["terminal"], own, "{out}");

    for (name, target) in [("mine", &["."][..]), ("again", &[])] {
        let set = [&["agent", "set", "--name", name][..], target].concat();
        assert_eq!(pane.phux(&set).status, 0, "{set:?}");
        for show in [
            &["agent", "show", "--json"][..],
            &["agent", "show", ".", "--json"],
        ] {
            let shown = pane.phux(show).json();
            assert_eq!(shown["agents"][0]["terminal"], own, "{shown}");
            assert_eq!(shown["agents"][0]["agent"]["id"], name, "{shown}");
        }
    }
    assert_eq!(pane.phux(&["agent", "clear"]).status, 0);
    let still = shown(&server.run(&["agent", "show", ".", "--json"]).1);
    assert_eq!(still["agents"][0]["agent"]["id"], "other", "{still}");
    let own = own.as_str().unwrap();
    let cleared = shown(&server.run(&["agent", "show", own, "--json"]).1);
    assert_ne!(cleared["agents"][0]["agent"]["id"], "again", "{cleared}");
}
