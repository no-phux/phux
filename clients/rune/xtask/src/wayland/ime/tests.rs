//! The diagnostic on a virtual clock: whole runs against the fake
//! executables (src/bin/wayland-fake.rs, symlinked under each name), and
//! single observations of `sh -c` scripts. There is no route to an
//! installed phux, a production socket, or a real display.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;

use super::*;

mod commands;

/// A virtual clock, and `env` for every child. Each command costs 0.25 virtual seconds (or its mode's
/// own cost) and runs for real, but fails as a timeout when its virtual
/// budget was too small; `during` runs just before each command.
#[derive(Default)]
struct Fake {
    now: Cell<f64>,
    mode: String,
    env: Vec<(String, String)>,
    during: RefCell<Option<Box<dyn Fn()>>>,
    calls: RefCell<Vec<(Vec<String>, f64)>>,
}

impl Host for Rc<Fake> {
    fn now(&self) -> f64 {
        self.now.get()
    }

    fn sleep(&self, seconds: f64) {
        // Let the real fakes start, without charging host scheduling time
        // against the virtual deadline.
        std::thread::sleep(Duration::from_millis(20));
        self.now.set(self.now.get() + seconds);
    }

    fn spawn(&self, command: &mut Command) -> std::io::Result<Child> {
        command.envs(self.env.clone()).spawn()
    }

    fn run(&self, command: &mut Command, timeout: f64) -> Result<i32> {
        command.envs(self.env.clone());
        let argv = std::iter::once(command.get_program()).chain(command.get_args());
        let argv: Vec<String> = argv.map(|a| a.to_string_lossy().into_owned()).collect();
        self.calls.borrow_mut().push((argv.clone(), timeout));
        if let Some(during) = &*self.during.borrow() {
            during();
        }
        let hung = self.mode == "hung-tree" && argv == ["swaymsg", "-t", "get_tree"];
        let activation = argv == ["fcitx5-remote", "-o"];
        let work = match self.mode.as_str() {
            _ if hung => f64::INFINITY,
            "slow-activation" if activation => 1.25,
            "activation-exceeds-deadline" if activation => 10.0,
            _ => 0.25,
        };
        self.now.set(self.now.get() + work.min(timeout));
        // A real host bound, and a real timeout and kill for the hung command.
        let code = Instant::now().run(command, if hung { timeout } else { 10.0 })?;
        ensure!(work <= timeout, "timed out after {timeout}s");
        Ok(code)
    }
}

fn json_lines(path: &Path) -> Vec<Value> {
    let text = fs::read_to_string(path).unwrap();
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn secs(value: &Value) -> f64 {
    value.as_f64().unwrap()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// A diagnostic in `root` against the fakes in `mode`, at virtual time 0.
fn against_fakes(root: &Path, mode: &str) -> (Rc<Fake>, Diagnostic) {
    // Cargo uplifts `wayland-fake` into the profile directory: the test's
    // grandparent before Cargo 1.100 (`deps/`), further up in its build-dir
    // layout (`build/xtask/<hash>/out/`).
    let exe = std::env::current_exe().unwrap();
    let fake = exe
        .ancestors()
        .skip(1)
        .map(|dir| dir.join("wayland-fake"))
        .find(|fake| fake.is_file())
        .unwrap_or_else(|| panic!("wayland-fake is not built beside {}", exe.display()));
    let names = "fcitx5 rune-fake dbus-send swaymsg fcitx5-remote wtype phux-fake grim";
    for name in names.split(' ') {
        std::os::unix::fs::symlink(&fake, root.join(name)).unwrap();
    }
    let dir = root.display().to_string();
    let env = [
        ("PATH", format!("{dir}:/usr/bin:/bin")),
        ("STATE", dir.clone()),
        ("MODE", mode.into()),
    ];
    let env = env.map(|(k, v)| (k.to_owned(), v)).to_vec();
    let host = Rc::new(Fake {
        mode: mode.to_owned(),
        env,
        ..Fake::default()
    });
    let [app, phux] = ["rune-fake", "phux-fake"].map(|name| format!("{dir}/{name}"));
    let args = [dir, app, phux, "fake.socket".into(), "fresh-ime".into()];
    (
        Rc::clone(&host),
        Diagnostic::new(args, Box::new(host)).unwrap(),
    )
}

/// What a whole run left behind.
struct Run {
    code: u8,
    calls: Vec<Vec<String>>,
    stages: Vec<Value>,
    files: BTreeMap<String, String>,
}

impl Run {
    fn stages(&self, stage: &str) -> Vec<&Value> {
        self.stages.iter().filter(|s| s["stage"] == stage).collect()
    }

    fn failure(&self) -> &str {
        self.stages("failure")[0]["error"].as_str().unwrap()
    }

    fn typed(&self) -> Vec<&Vec<String>> {
        self.calls.iter().filter(|c| c[0] == "wtype").collect()
    }
}

/// The whole diagnostic in `mode`; every owned child must be reaped.
fn run_driver(mode: &str) -> Run {
    let directory = tempfile::Builder::new()
        .prefix("wayland-ime-")
        .tempdir()
        .unwrap();
    let root = directory.path();
    let code = against_fakes(root, mode).1.run().unwrap();
    let calls = json_lines(&root.join("calls"));
    let calls = calls
        .into_iter()
        .map(|c| serde_json::from_value(c).unwrap())
        .collect();
    let stages = json_lines(&root.join(STAGES));
    for stage in stages.iter().filter(|s| s["stage"] == "process-start") {
        let pid = Pid::from_raw(i32::try_from(stage["pid"].as_i64().unwrap()).unwrap());
        assert_eq!(
            kill(pid, None),
            Err(nix::errno::Errno::ESRCH),
            "owned children must be reaped"
        );
    }
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(root).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        if name.starts_with("wayland-") {
            let text = String::from_utf8_lossy(&fs::read(root.join(&name)).unwrap()).into_owned();
            files.insert(name, text);
        }
    }
    Run {
        code,
        calls,
        stages,
        files,
    }
}

/// Each mode on its own thread, the runs in order.
#[allow(
    clippy::needless_collect,
    reason = "every run starts before any is joined"
)]
fn run_modes<'a>(modes: &[&'a str]) -> Vec<(&'a str, Run)> {
    std::thread::scope(|scope| {
        let runs: Vec<_> = modes
            .iter()
            .map(|&m| (m, scope.spawn(move || run_driver(m))))
            .collect();
        runs.into_iter()
            .map(|(mode, run)| (mode, run.join().unwrap()))
            .collect()
    })
}

/// The failure path left every capture, or the record of its failed attempt.
fn assert_failure_evidence(run: &Run) {
    assert_eq!(run.code, 1);
    assert_eq!(run.stages("failure-liveness").len(), 1);
    let captures = "seats-failure.json tree-failure.json context-failure.log \
                    engine-failure.log state-failure.log terminal-failure.log";
    for artifact in captures
        .split_whitespace()
        .map(|a| format!("wayland-ime-{a}"))
    {
        if !run.files.contains_key(&artifact) {
            assert!(
                run.files
                    .contains_key(&format!("{artifact}.failed.stdout.log"))
            );
            assert!(
                run.files
                    .contains_key(&format!("{artifact}.failed.stderr.log"))
            );
            let errors = run.stages("command-observation-failed");
            assert!(
                errors.iter().any(|s| s["artifact"] == *artifact),
                "{artifact}"
            );
        }
    }
    assert!(run.files["wayland-ime-terminal-failure.log"].contains("full snapshot row"));
    assert!(run.files.contains_key("wayland-ime-failed.png"));
    let stamped = |s: &Value| s["time"].is_string() && s["elapsed"].is_f64();
    assert!(run.stages.iter().all(stamped));
}

#[test]
fn a_single_composition_is_echoed_and_committed() {
    let run = run_driver("success");
    assert_eq!(run.code, 0, "{:#?}", run.stages);
    assert_eq!(run.typed(), [&argv(KEYS)]);
    assert!(run.calls.contains(&argv("fcitx5-remote -o")));
    let app = &run.files["wayland-ime-app.log"];
    for traffic in [
        "set_cursor_rectangle",
        "done(47)",
        "ni’hao",
        "commit_string",
    ] {
        assert!(app.contains(traffic), "{traffic}");
    }
    assert!(run.files["wayland-ime-terminal.log"].contains("full snapshot row"));
    assert_eq!(run.stages("process-reaped").len(), 2);
    assert_eq!(run.stages("injection-start").len(), 1);
    assert_eq!(run.stages("echo-and-app-commit-observed").len(), 1);
    assert!(run.files.contains_key("wayland-ime-bus-owner.log"));
    assert!(run.files.contains_key("wayland-ime-tree-before.json"));
    // Each command ran within its own cap and the shared deadline.
    for start in run.stages("command-start") {
        assert!(secs(&start["timeout"]) <= secs(&start["cap"]), "{start}");
    }
}

#[test]
fn a_cold_activation_may_outlast_a_probe_but_is_never_replayed() {
    let run = run_driver("slow-activation");
    assert_eq!(run.code, 0, "{:#?}", run.stages);
    let activation = argv("fcitx5-remote -o");
    assert_eq!(run.calls.iter().filter(|c| **c == activation).count(), 1);
    assert_eq!(run.typed().len(), 1);
    let attempt = |s: &&Value| s["artifact"] == "wayland-ime-activate.log";
    let attempts: Vec<_> = run.stages.iter().filter(attempt).collect();
    assert_eq!(attempts[1]["stage"], "command-observation-published");
    let took = secs(&attempts[1]["elapsed"]) - secs(&attempts[0]["elapsed"]);
    assert!(close(took, 1.25), "{took}");
    assert!(secs(&run.stages("injection-start")[0]["elapsed"]) < STARTUP);
    assert_eq!(run.stages("process-reaped").len(), 2);
}

#[test]
fn activation_cannot_extend_the_shared_startup_deadline() {
    let run = run_driver("activation-exceeds-deadline");
    assert!(run.typed().is_empty());
    assert!(close(secs(&run.stages("failure")[0]["elapsed"]), STARTUP));
    let attempt = |s: &&Value| s["artifact"] == "wayland-ime-activate.log";
    let attempts: Vec<_> = run.stages.iter().filter(attempt).collect();
    assert_eq!(attempts[1]["stage"], "command-observation-failed");
    assert!(attempts[1]["error"].as_str().unwrap().contains("timed out"));
    assert_failure_evidence(&run);
}

#[test]
fn wrong_owners_profiles_and_failed_commands_never_inject() {
    let cases = [
        ("wrong-focus", "keyboard focus"),
        ("wrong-app-id", "keyboard focus"),
        ("no-context", "focused Rune Wayland context"),
        ("split-context", "focused Rune"),
        ("wrong-frontend", "focused Rune"),
        ("profile-only", "effective Pinyin"),
        ("inactive", "effective Pinyin"),
        ("no-bus", "owns org.fcitx.Fcitx5"),
        ("wrong-bus-pid", "not the owned daemon"),
        ("stale-session", "stale session"),
        ("activation-fails", "command failed (4)"),
        ("tree-command-fails", "command failed (6)"),
        ("dead-rune-fake", "app exited (7)"),
        ("dead-fcitx5", "fcitx exited (7)"),
        ("hung-tree", "restarted Rune PID has keyboard focus"),
    ];
    let runs = run_modes(&cases.map(|(mode, _)| mode));
    for ((mode, run), (_, message)) in runs.iter().zip(cases) {
        assert!(run.failure().contains(message), "{mode}: {}", run.failure());
        assert!(run.typed().is_empty(), "{mode}");
        assert!(
            secs(&run.stages("failure")[0]["elapsed"]) <= STARTUP,
            "{mode}"
        );
        assert_failure_evidence(run);
    }
    let hung = run_driver_failed_tree(&runs[runs.len() - 1].1);
    assert!(
        hung.iter().any(|error| error.contains("timed out")),
        "{hung:?}"
    );
}

/// The errors of the failed attempts to read sway's tree before injection.
fn run_driver_failed_tree(run: &Run) -> Vec<&str> {
    let failed = run.stages("command-observation-failed");
    let tree = failed
        .iter()
        .filter(|s| s["artifact"] == "wayland-ime-tree-before.json");
    tree.map(|s| s["error"].as_str().unwrap()).collect()
}

#[test]
fn no_replay_or_false_success_after_composition() {
    let modes = "typing-fails app-dies-during-composition no-commit plain-ascii wrong-chinese \
                 no-echo empty-snapshot";
    let modes: Vec<&str> = modes.split_whitespace().collect();
    for (mode, run) in run_modes(&modes) {
        assert_eq!(run.code, 1, "{mode}");
        assert_eq!(run.typed(), [&argv(KEYS)], "{mode}");
        assert_eq!(run.stages("failure-liveness").len(), 1, "{mode}");
        assert!(
            run.files.contains_key("wayland-ime-terminal-failure.log"),
            "{mode}"
        );
        if mode == "no-commit" {
            assert!(
                run.failure().contains("no commit_string"),
                "{}",
                run.failure()
            );
        }
    }
}

#[test]
fn a_late_keyboard_is_observed_before_the_app_spawns() {
    let run = run_driver("late-seat");
    assert_eq!(run.code, 0, "{:#?}", run.stages);
    let seen = run.files["wayland-fixture-seats.log"].lines();
    let seen: Vec<Value> = seen.map(|l| serde_json::from_str(l).unwrap()).collect();
    let capabilities: Vec<_> = seen
        .iter()
        .map(|o| o["capabilities"].as_u64().unwrap())
        .collect();
    assert_eq!(capabilities, [0, 0, 2]);
    assert!(seen.iter().all(|o| o["app_exists"] == false));
    let seats: Value = serde_json::from_str(&run.files["wayland-ime-seats-before.json"]).unwrap();
    assert_eq!(seats, json!([{"name": "seat0", "capabilities": 2}]));
    assert_eq!(
        run.calls
            .iter()
            .filter(|c| **c == argv("swaymsg -r -t get_seats"))
            .count(),
        3
    );
    assert_eq!(run.typed().len(), 1);
}

#[test]
fn no_keyboard_exhausts_the_deadline_without_the_app_or_typing() {
    let run = run_driver("no-keyboard");
    assert!(
        run.failure()
            .contains("seat0 keyboard capability before app spawn")
    );
    assert!(
        !run.calls
            .iter()
            .any(|c| c[0] == "rune-fake" || c[0] == "wtype")
    );
    let started = run.stages("process-start");
    assert_eq!(
        started.iter().map(|s| &s["name"]).collect::<Vec<_>>(),
        ["fcitx"]
    );
    assert!(close(secs(&run.stages("failure")[0]["elapsed"]), STARTUP));
    let seats: Value = serde_json::from_str(&run.files["wayland-ime-seats-before.json"]).unwrap();
    assert_eq!(seats, json!([{"name": "seat0", "capabilities": 0}]));
    assert_failure_evidence(&run);
}

#[test]
fn a_malformed_seat_reply_keeps_its_raw_evidence_and_never_spawns_the_app() {
    let run = run_driver("malformed-seats");
    assert!(
        run.failure()
            .contains("seat0 keyboard capability before app spawn")
    );
    assert!(
        !run.calls
            .iter()
            .any(|c| c[0] == "rune-fake" || c[0] == "wtype")
    );
    assert_eq!(
        run.files["wayland-ime-seats-before.json"],
        "not seat JSON\n"
    );
    assert_eq!(
        run.files["wayland-ime-seats-failure.json"],
        "not seat JSON\n"
    );
    assert_failure_evidence(&run);
}

#[test]
fn the_echo_budget_is_two_seconds_from_the_single_injection() {
    let directory = tempfile::tempdir().unwrap();
    let (host, mut driver) = against_fakes(directory.path(), "success");
    host.now.set(200.0);
    driver.deadline = 209.0;
    driver.compose().unwrap();
    let calls = host.calls.borrow();
    assert_eq!(calls[0], (argv(KEYS), 5.0));
    assert_eq!(calls.iter().filter(|(c, _)| c[0] == "wtype").count(), 1);
    assert!(close(driver.deadline, 202.25), "{}", driver.deadline);
}
