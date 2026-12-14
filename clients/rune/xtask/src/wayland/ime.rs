//! `wayland-ime SCRATCH BINARY PHUX SOCKET SESSION`: qualify-wayland's private-bus
//! IME diagnostic. One 9s startup budget covers every wait and command; there is
//! no quiet-frame gate, retry, or Unicode injection. Each step is a JSON line in
//! `wayland-ime-stages.log`; raw `WAYLAND_DEBUG` logs survive success and failure.

#[cfg(test)]
mod tests;

use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::os::unix::process::ExitStatusExt as _;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail, ensure};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use regex::Regex;
use serde_json::{Map, Value, json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const STARTUP: f64 = 9.0;
/// One composition, candidate included. Control, not Shift (Pinyin to English).
const KEYS: &str = "wtype -k Control_L -s 500 nihao -s 800 1 -s 500 -k Return";
const ECHO: &str = r"(?m)^\$ 你好$";
const DBUS: &str = "dbus-send --session --print-reply";
const BUS: &str = "--dest=org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus";
const FCITX: &str = "--dest=org.fcitx.Fcitx5 /controller org.fcitx.Fcitx.Controller1.DebugInfo";
/// qualify-wayland exports *.log/*.json/*.png, not *.jsonl or *.stderr.
const STAGES: &str = "wayland-ime-stages.log";

pub(crate) fn main(args: Vec<String>) -> Result<u8> {
    let Ok(args) = <[String; 5]>::try_from(args) else {
        bail!("usage: cargo xtask wayland-ime SCRATCH BINARY PHUX SOCKET SESSION")
    };
    Diagnostic::new(args, Box::new(Instant::now()))?.run()
}

fn argv(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

fn found(pattern: &str, text: &str) -> Result<bool> {
    Ok(Regex::new(pattern)?.is_match(text))
}

/// Sway's focused leaf is the keyboard owner, not an ancestor focus list.
fn rune_focused(node: &Value, pid: u32) -> bool {
    let rune = node["app_id"] == "sh.phux.rune" && node["pid"] == pid;
    let children = ["nodes", "floating_nodes"].map(|key| node[key].as_array());
    let mut children = children.into_iter().flatten().flatten();
    (rune && node["focused"] == true) || children.any(|child| rune_focused(child, pid))
}

/// fcitx's `DebugInfo` is human-readable, not a stable API: accept only the
/// known tokens on ONE context line, and never infer focus from the profile.
fn focused_context(info: &str) -> bool {
    let wanted = ["program:sh.phux.rune", "frontend:wayland_v2", "focus:1"];
    info.replace(r"\n", "\n").lines().any(|line| {
        let tokens = line.split(|c: char| c.is_whitespace() || c == '"' || c == '\\');
        wanted.iter().all(|w| tokens.clone().any(|t| t == *w))
    })
}

/// Whether sway's `GET_SEATS` reply gives seat0 a keyboard; a reply of any
/// other shape fails closed.
fn seat_keyboard_ready(reply: &str) -> Result<bool> {
    let list: Vec<Map<String, Value>> = serde_json::from_str(reply).context("not a seat list")?;
    let Some(seat0) = list.iter().rfind(|seat| seat["name"] == "seat0") else {
        return Ok(false);
    };
    let bits = seat0.get("capabilities").and_then(Value::as_u64);
    Ok(bits.context("seat0's capabilities are not a nonnegative integer")? & 2 != 0)
}

/// The clock, and how children start; the tests' clock is virtual.
trait Host {
    fn now(&self) -> f64;
    fn sleep(&self, seconds: f64);

    fn spawn(&self, command: &mut Command) -> std::io::Result<Child> {
        command.spawn()
    }

    /// `command`'s exit code (`-N` for signal N); it is killed at `timeout`.
    fn run(&self, command: &mut Command, timeout: f64) -> Result<i32> {
        let program = command.get_program().to_string_lossy().into_owned();
        let mut child = self.spawn(command).context(program.clone())?;
        if let Some(status) = wait(&mut child, timeout)? {
            return Ok(code(status));
        }
        child.kill().ok();
        child.wait()?;
        bail!("{program} timed out after {timeout}s")
    }
}

impl Host for Instant {
    fn now(&self) -> f64 {
        self.elapsed().as_secs_f64()
    }

    fn sleep(&self, seconds: f64) {
        std::thread::sleep(Duration::from_secs_f64(seconds.max(0.0)));
    }
}

/// The child's status once it exits, or `None` after `seconds`.
fn wait(child: &mut Child, seconds: f64) -> Result<Option<ExitStatus>> {
    let deadline = Instant::now() + Duration::from_secs_f64(seconds.max(0.0));
    loop {
        match child.try_wait()? {
            None if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            status => return Ok(status),
        }
    }
}

fn code(status: ExitStatus) -> i32 {
    status
        .code()
        .or_else(|| status.signal().map(|n| -n))
        .unwrap_or(0)
}

/// SIGTERM a live child, give it a second, then SIGKILL; its exit code.
fn reap(child: &mut Child) -> Option<i32> {
    if child.try_wait().ok().flatten().is_none() {
        kill(Pid::from_raw(child.id().cast_signed()), Signal::SIGTERM).ok();
    }
    if !matches!(wait(child, 1.0), Ok(Some(_))) {
        child.kill().ok();
    }
    child.wait().ok().map(code)
}

fn command(args: &[String]) -> Command {
    let mut command = Command::new(&args[0]);
    command.args(&args[1..]);
    command
}

struct Diagnostic {
    root: PathBuf,
    log: File,
    snapshot: Vec<String>,
    app: Vec<String>,
    host: Box<dyn Host>,
    /// Owned children, in spawn order.
    children: Vec<(&'static str, Child)>,
    started: f64,
    deadline: f64,
}

impl Diagnostic {
    fn new(args: [String; 5], host: Box<dyn Host>) -> Result<Self> {
        let [scratch, binary, phux, socket, session] = args;
        let root = PathBuf::from(scratch);
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(root.join(STAGES))?;
        let strings = |items: [&str; 5]| items.map(str::to_owned).to_vec();
        let started = host.now();
        Ok(Self {
            log,
            root,
            snapshot: strings([&phux, "--socket", &socket, "snapshot", &session]),
            app: strings([&binary, "--socket", &socket, "--session", &session]),
            host,
            children: Vec::new(),
            started,
            deadline: started + STARTUP,
        })
    }

    /// Append `fields` (an object), stamped, to the stage log.
    fn event(&self, stage: &str, mut fields: Value) -> Result<()> {
        fields["time"] = OffsetDateTime::now_utc().format(&Rfc3339)?.into();
        fields["elapsed"] = (self.host.now() - self.started).into();
        fields["stage"] = stage.into();
        Ok(writeln!(&self.log, "{fields}")?)
    }

    /// What the observation `wayland-ime-NAME` runs.
    fn probe(&self, name: &str) -> Vec<String> {
        let bus = |method| argv(&format!("{DBUS} {BUS}.{method} string:org.fcitx.Fcitx5"));
        match name.split(['-', '.']).collect::<Vec<_>>()[..] {
            ["bus", "log"] => bus("NameHasOwner"),
            ["bus", "owner", _] => bus("GetNameOwner"),
            ["bus", "pid", _] => bus("GetConnectionUnixProcessID"),
            ["seats", ..] => argv("swaymsg -r -t get_seats"),
            ["tree", ..] => argv("swaymsg -t get_tree"),
            ["context", ..] => argv(&format!("{DBUS} {FCITX}")),
            ["engine", ..] => argv("fcitx5-remote -n"),
            ["state", ..] => argv("fcitx5-remote"),
            ["terminal", ..] => self.snapshot.clone(),
            _ => vec![
                "grim".into(),
                self.root
                    .join("wayland-ime-failed.png")
                    .display()
                    .to_string(),
            ],
        }
    }

    /// A 1s observation of `probe(name)`.
    fn observe(&self, name: &str) -> Result<String> {
        self.command(&self.probe(name), name, 1.0)
    }

    /// Run `args` as the observation `wayland-ime-NAME`, within `cap` and the
    /// deadline. Only a completed success replaces the artifact and its
    /// `.stderr.log` (even if a parser then rejects it); a failed attempt's
    /// output is kept as `.failed.stdout.log` and `.failed.stderr.log`.
    fn command(&self, args: &[String], name: &str, cap: f64) -> Result<String> {
        let artifact = format!("wayland-ime-{name}");
        let timeout = cap.min(self.deadline - self.host.now());
        if timeout <= 0.0 {
            let fields = json!({"artifact": artifact, "status": "deadline-expired"});
            self.event("command-not-executed", fields)?;
            bail!("deadline expired before {artifact}");
        }
        let fields = json!({"argv": args, "artifact": artifact, "cap": cap, "timeout": timeout});
        self.event("command-start", fields)?;
        let [out, err] = ["out", "err"].map(|s| self.root.join(format!("{artifact}.{s}.partial")));
        let mut command = command(args);
        command.stdout(File::create(&out)?);
        command.stderr(File::create(&err)?);
        let outcome = self.host.run(&mut command, timeout).and_then(|code| {
            ensure!(code == 0, "command failed ({code}): {}", args.join(" "));
            Ok(String::from_utf8_lossy(&fs::read(&out)?).into_owned())
        });
        let [stdout, stderr] = match outcome {
            Ok(_) => [artifact.clone(), format!("{artifact}.stderr.log")],
            Err(_) => ["stdout", "stderr"].map(|s| format!("{artifact}.failed.{s}.log")),
        };
        fs::rename(&out, self.root.join(&stdout))?;
        fs::rename(&err, self.root.join(&stderr))?;
        let Err(error) = outcome else {
            let fields = json!({"artifact": artifact});
            self.event("command-observation-published", fields)?;
            return outcome;
        };
        let mut fields = json!({"artifact": artifact, "stdout": stdout, "stderr": stderr});
        fields["error"] = format!("{error:#}").into();
        self.event("command-observation-failed", fields)?;
        Err(error)
    }

    /// Start an owned child under `WAYLAND_DEBUG=1`, all its output in `log`.
    fn spawn(&mut self, name: &'static str, args: &[String], log: &str) -> Result<()> {
        let log = File::create(self.root.join(log))?;
        let mut command = command(args);
        command.env("WAYLAND_DEBUG", "1").stdout(log.try_clone()?);
        let child = self.host.spawn(command.stderr(log)).context(name)?;
        let fields = json!({"name": name, "pid": child.id(), "argv": args});
        self.children.push((name, child));
        self.event("process-start", fields)
    }

    fn pid(&self, name: &str) -> Result<u32> {
        let child = self.children.iter().find(|(n, _)| *n == name);
        Ok(child.context(format!("no {name}"))?.1.id())
    }

    /// Fail if any owned child has exited.
    fn alive(&mut self) -> Result<()> {
        for (name, child) in &mut self.children {
            if let Some(status) = child.try_wait()? {
                bail!("{name} exited ({}), pid {}", code(status), child.id());
            }
        }
        Ok(())
    }

    /// Poll `ready` until it holds by the deadline (work that ends past it
    /// does not count).
    #[allow(clippy::while_float)]
    fn wait_for(&mut self, name: &str, ready: fn(&Self) -> Result<bool>) -> Result<()> {
        while self.host.now() < self.deadline {
            self.alive().context(name.to_owned())?;
            let holds = ready(self).context(name.to_owned())?;
            self.alive().context(name.to_owned())?;
            if holds && self.host.now() < self.deadline {
                return self.event("predicate-ready", json!({"predicate": name}));
            }
            let left = self.deadline - self.host.now();
            self.host.sleep(left.clamp(0.0, 0.1));
        }
        bail!("timed out waiting for {name}")
    }

    fn focused(&self) -> Result<bool> {
        let tree = serde_json::from_str(&self.observe("tree-before.json")?)?;
        Ok(rune_focused(&tree, self.pid("app")?))
    }

    fn context(&self) -> Result<bool> {
        Ok(focused_context(&self.observe("context-before.log")?))
    }

    /// The owned daemon's D-Bus name, then the app once seat0 has a keyboard,
    /// then focus, context, a fresh prompt and an active Pinyin engine.
    fn startup(&mut self) -> Result<()> {
        // Foreground fcitx (no -d): its PID, like the app's, is owned and reaped.
        self.spawn("fcitx", &argv("fcitx5"), "wayland-fcitx5.log")?;
        self.wait_for("fcitx owns org.fcitx.Fcitx5", |d| {
            found(r"\bboolean true\b", &d.observe("bus.log")?)
        })?;
        self.observe("bus-owner.log")?;
        let pid = format!(r"\buint32 {}\b", self.pid("fcitx")?);
        let ours = found(&pid, &self.observe("bus-pid.log")?)?;
        ensure!(ours, "fcitx's D-Bus owner is not the owned daemon");
        // D-Bus ownership can precede fcitx's virtual keyboard. On Sway 1.9,
        // creating text-input only after mapping can miss the focus replay.
        self.wait_for("seat0 keyboard capability before app spawn", |d| {
            seat_keyboard_ready(&d.observe("seats-before.json")?)
        })?;
        self.spawn("app", &self.app.clone(), "wayland-ime-app.log")?;
        self.wait_for("restarted Rune PID has keyboard focus", Self::focused)?;
        self.wait_for("focused Rune Wayland context (DebugInfo)", Self::context)?;
        self.wait_for("fresh IME session prompt", |d| {
            let text = d.observe("terminal-before.log")?;
            ensure!(!found(ECHO, &text)?, "echo already there (stale session)");
            Ok(text.lines().any(|line| line == "$"))
        })?;
        // Activation may cold-load Pinyin addons; it is not a readiness probe.
        // It still shares the startup deadline and is never replayed.
        self.command(&argv("fcitx5-remote -o"), "activate.log", STARTUP)?;
        self.wait_for("effective Pinyin engine and active state 2", |d| {
            let engine = d.observe("engine-before.log")?;
            let state = d.observe("state-before.log")?;
            Ok((engine.trim(), state.trim()) == ("pinyin", "2"))
        })?;
        let context = "focused Rune Wayland context after activation";
        self.wait_for(context, Self::context)?;
        let owner = "restarted Rune keyboard owner before injection";
        self.wait_for(owner, Self::focused)
    }

    /// One injection, never replayed, then the server's echo and the app's
    /// own commit within 2s.
    fn compose(&mut self) -> Result<()> {
        self.alive()?;
        let early = self.host.now() < self.deadline;
        ensure!(early, "the startup deadline expired before injection");
        let pids: Vec<_> = self.children.iter().map(|(_, c)| c.id()).collect();
        self.event("injection-start", json!({"pids": pids}))?;
        self.deadline = self.host.now() + 5.0;
        self.command(&argv(KEYS), "wtype.log", 5.0)?;
        self.alive()?;
        self.deadline = self.host.now() + 2.0;
        self.wait_for("exact server echo $ 你好", |d| {
            found(ECHO, &d.observe("terminal.log")?)
        })?;
        // No assumption about Pinyin preedit spelling or segmentation; the raw
        // log keeps all preedit, cursor, enable/enter and commit/done traffic.
        let protocol = fs::read(self.root.join("wayland-ime-app.log"))?;
        let commit = r#"zwp_text_input_v3@\d+\.commit_string\("你好"\)"#;
        let committed = found(commit, &String::from_utf8_lossy(&protocol))?;
        ensure!(committed, "echoed, but the app sent no commit_string(你好)");
        let early = self.host.now() < self.deadline;
        ensure!(early, "the 2s echo deadline expired");
        self.event("echo-and-app-commit-observed", json!({}))
    }

    /// Seven failure-only captures, each capped at 1s; never extends startup.
    fn evidence(&mut self) -> Result<()> {
        let mut states = Vec::new();
        for (name, child) in &mut self.children {
            states.push(json!([name, child.id(), child.try_wait()?.map(code)]));
        }
        self.event("failure-liveness", json!({"processes": states}))?;
        let captures = "seats-failure.json tree-failure.json context-failure.log \
                        engine-failure.log state-failure.log terminal-failure.log grim.log";
        for name in captures.split_whitespace() {
            self.deadline = self.host.now() + 1.0;
            // A failed capture is already in the stage log; the rest still run.
            self.observe(name).ok();
        }
        Ok(())
    }

    /// 0 when the composition was observed, 1 after a recorded failure;
    /// owned children are reaped, newest first, either way.
    fn run(&mut self) -> Result<u8> {
        let code = self.startup().and_then(|()| self.compose()).map(|()| 0);
        let code = code.or_else(|error| {
            let error = format!("{error:#}");
            eprintln!("qualify: wayland IME: {error}");
            self.event("failure", json!({"error": error}))?;
            self.evidence().map(|()| 1)
        });
        while let Some((name, mut child)) = self.children.pop() {
            let (pid, code) = (child.id(), reap(&mut child));
            let fields = json!({"name": name, "pid": pid, "returncode": code});
            self.event("process-reaped", fields)?;
        }
        code
    }
}
