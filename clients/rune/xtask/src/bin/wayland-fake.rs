//! Test fixture only: every external executable the `wayland-ime`
//! diagnostic runs, faked. The tests symlink this binary as fcitx5,
//! rune-fake, dbus-send, swaymsg, fcitx5-remote, wtype, phux-fake and grim
//! and it acts on its own name (`argv[0]`), with `$STATE` as the shared
//! state directory and `$MODE` as the scenario. There is no route to an
//! installed phux, a production socket, or a real display.

#![allow(
    clippy::unwrap_used,
    clippy::print_stdout,
    reason = "a fixture: a broken step aborts it loudly, and stdout is its reply"
)]

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use nix::fcntl::{FcntlArg, OFlag, fcntl};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use serde_json::json;

struct Fake {
    root: PathBuf,
    mode: String,
    args: Vec<String>,
}

fn append(path: &Path, text: &str) {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

fn read_int(path: &Path) -> i32 {
    fs::read_to_string(path).unwrap().trim().parse().unwrap()
}

impl Fake {
    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn is(&self, mode: &str) -> bool {
        self.mode == mode
    }

    fn seats(&self) -> String {
        if self.is("malformed-seats") {
            return "not seat JSON".to_owned();
        }
        let countfile = self.path("seat-count");
        let count = if countfile.exists() {
            read_int(&countfile) + 1
        } else {
            1
        };
        fs::write(&countfile, count.to_string()).unwrap();
        let late = self.is("late-seat") && count < 3;
        let capabilities = if late || self.is("no-keyboard") { 0 } else { 2 };
        fs::write(self.path("seat0-capabilities"), capabilities.to_string()).unwrap();
        let app_exists = self.path("rune-fake.pid").exists();
        let seen = json!({"capabilities": capabilities, "app_exists": app_exists});
        append(
            &self.path("wayland-fixture-seats.log"),
            &format!("{seen}\n"),
        );
        json!([{"name": "seat0", "capabilities": capabilities}]).to_string()
    }

    /// fcitx5 and the app: record the pid, then run until signalled.
    fn daemon(&self, name: &str) -> u8 {
        let pending = self.path(&format!("{name}.pid.tmp"));
        fs::write(&pending, std::process::id().to_string()).unwrap();
        fs::rename(&pending, self.path(&format!("{name}.pid"))).unwrap();
        assert_eq!(std::env::var("WAYLAND_DEBUG").unwrap(), "1");
        if self.mode == format!("dead-{name}") {
            return 7;
        }
        let app = name == "rune-fake";
        if app {
            assert_eq!(
                self.args,
                ["--socket", "fake.socket", "--session", "fresh-ime"]
            );
            let capabilities = read_int(&self.path("seat0-capabilities"));
            assert!(capabilities & 2 != 0, "app spawned without keyboard");
            // The app and the fake keyboard both append protocol records.
            let stdout = std::io::stdout();
            let flags = OFlag::from_bits_truncate(fcntl(&stdout, FcntlArg::F_GETFL).unwrap());
            fcntl(&stdout, FcntlArg::F_SETFL(flags | OFlag::O_APPEND)).unwrap();
            println!("[1.0] zwp_text_input_v3@12.enter(wl_surface@4)");
            println!("[1.1] -> zwp_text_input_v3@12.enable()");
        } else {
            assert!(self.args.is_empty(), "fcitx must remain foreground");
        }
        // Continuous cursor traffic must never become a quiet-frame readiness gate.
        loop {
            if app {
                println!("[2.0] -> zwp_text_input_v3@12.set_cursor_rectangle(1, 2, 3, 4)");
                println!("[2.1] -> zwp_text_input_v3@12.commit()");
            }
            sleep(Duration::from_millis(20));
        }
    }

    fn dbus_send(&self) -> u8 {
        let [.., before, last] = self.args.as_slice() else {
            return 2;
        };
        let method = if last.starts_with("string:") {
            before
        } else {
            last
        };
        if method.ends_with("NameHasOwner") {
            let ready = self.path("fcitx5.pid").exists() && !self.is("no-bus");
            println!("boolean {ready}");
        } else if method.ends_with("GetNameOwner") {
            println!("string \":1.0\"");
        } else if method.ends_with("GetConnectionUnixProcessID") {
            let pid = read_int(&self.path("fcitx5.pid"));
            println!("uint32 {}", pid + i32::from(self.is("wrong-bus-pid")));
        } else if self.is("split-context") {
            println!("program:sh.phux.rune frontend:wayland_v2 cap:52 focus:0");
            println!("program:other frontend:wayland_v2 cap:52 focus:1");
        } else {
            let focus = u8::from(!self.is("no-context"));
            let frontend = if self.is("wrong-frontend") {
                "x11"
            } else {
                "wayland_v2"
            };
            println!(
                "  string \"IC program:sh.phux.rune frontend:{frontend} cap:52 focus:{focus}\""
            );
        }
        0
    }

    fn swaymsg(&self) -> u8 {
        if self.args == ["-r", "-t", "get_seats"] {
            println!("{}", self.seats());
            return 0;
        }
        if self.is("tree-command-fails") {
            return 6;
        }
        if self.is("hung-tree") {
            sleep(Duration::from_secs(20));
        }
        let pidfile = self.path("rune-fake.pid");
        let pid = if pidfile.exists() {
            read_int(&pidfile)
        } else {
            0
        };
        let node = |pid, app_id, focused| json!({"pid": pid, "app_id": app_id, "focused": focused});
        let tree = match self.mode.as_str() {
            "wrong-focus" => json!({"nodes": [
                node(pid, "sh.phux.rune", false),
                node(pid + 1, "sh.phux.rune", true),
            ]}),
            "wrong-app-id" => node(pid, "other.app", true),
            _ => json!({"floating_nodes": [node(pid, "sh.phux.rune", true)]}),
        };
        println!("{tree}");
        0
    }

    fn fcitx5_remote(&self) -> u8 {
        match self.args.as_slice() {
            [o] if o == "-o" && self.is("activation-fails") => return 4,
            [n] if n == "-n" => println!(
                "{}",
                if self.is("profile-only") {
                    "keyboard-us"
                } else {
                    "pinyin"
                }
            ),
            [] => println!("{}", if self.is("inactive") { "1" } else { "2" }),
            _ => {}
        }
        0
    }

    fn wtype(&self) -> u8 {
        fs::write(self.path("injected"), "once").unwrap();
        if self.is("typing-fails") {
            return 5;
        }
        if self.is("app-dies-during-composition") {
            let pid = Pid::from_raw(read_int(&self.path("rune-fake.pid")));
            kill(pid, Signal::SIGTERM).unwrap();
            sleep(Duration::from_millis(50));
        }
        // Segmentation is intentionally unlike the historical "ni hao".
        let mut lines =
            String::from("[3.0] zwp_text_input_v3@12.preedit_string(\"ni’hao\", 0, 6)\n");
        if !self.is("no-commit") {
            lines.push_str("[3.1] zwp_text_input_v3@12.commit_string(\"你好\")\n");
        }
        lines.push_str("[3.2] zwp_text_input_v3@12.done(47)\n");
        append(&self.path("wayland-ime-app.log"), &lines);
        0
    }

    fn phux(&self) -> u8 {
        assert_eq!(
            self.args,
            ["--socket", "fake.socket", "snapshot", "fresh-ime"]
        );
        let injected = self.path("injected").exists();
        let echo = match self.mode.as_str() {
            "plain-ascii" if injected => "nihao",
            "wrong-chinese" if injected => "你号",
            "no-echo" | "empty-snapshot" if injected => "",
            _ if injected || self.is("stale-session") => "你好",
            _ => "",
        };
        if !(injected && self.is("empty-snapshot")) {
            if echo.is_empty() {
                println!("$");
            } else {
                println!("$ {echo}");
            }
            print!(
                "{}",
                "full snapshot row beyond the old four-row truncation\n".repeat(12)
            );
        }
        0
    }
}

fn main() -> std::process::ExitCode {
    let mut argv = std::env::args();
    let zero = argv.next().unwrap();
    let name = Path::new(&zero)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let fake = Fake {
        root: std::env::var("STATE").unwrap().into(),
        mode: std::env::var("MODE").unwrap(),
        args: argv.collect(),
    };
    let call: Vec<&str> = std::iter::once(name.as_str())
        .chain(fake.args.iter().map(String::as_str))
        .collect();
    append(&fake.path("calls"), &format!("{}\n", json!(call)));
    let code = match name.as_str() {
        "fcitx5" | "rune-fake" => fake.daemon(&name),
        "dbus-send" => fake.dbus_send(),
        "swaymsg" => fake.swaymsg(),
        "fcitx5-remote" => fake.fcitx5_remote(),
        "wtype" => fake.wtype(),
        "phux-fake" => fake.phux(),
        "grim" => {
            fs::write(
                fake.args.last().unwrap(),
                "fake fixture, not an app screenshot",
            )
            .unwrap();
            0
        }
        _ => 0,
    };
    code.into()
}
