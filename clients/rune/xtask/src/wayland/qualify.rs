//! Prove the packaged app works on Wayland the way a person uses it: a real
//! window on a wlroots compositor (a headless sway), typed into, pasted
//! into, copied from and rescaled. `qualify` runs this on Linux when the
//! tools are installed.
//!
//! ```text
//! cargo xtask qualify-wayland BINARY PHUX SOCKET SCRATCH
//! ```
//!
//! SOCKET is a running same-source server. Needs sway, wtype, wl-clipboard
//! and grim; with fcitx5 and its pinyin addon it also composes Chinese
//! through an input method. Leaves wayland-*.png and wayland-*.log in
//! SCRATCH.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{Result, anyhow};

use crate::cli::Exit;
use crate::isolated::{Clean, Owned, cat, logged, shell_code, which};

const SESSION: &str = "rune-wayland";
const SIZE: (u32, u32) = (1280, 800);
const USAGE: &str = "usage: cargo xtask qualify-wayland BINARY PHUX SOCKET SCRATCH";

fn fail(message: impl std::fmt::Display) -> anyhow::Error {
    anyhow!(format!("qualify: wayland: {message}"))
}

fn path(p: &Path) -> String {
    p.display().to_string()
}

/// Run to completion; a nonzero status ends the run with it (`set -e`).
fn checked(mut command: Command) -> Result<()> {
    let status = command
        .status()
        .map_err(|e| fail(format!("{}: {e}", command.get_program().to_string_lossy())))?;
    match shell_code(status) {
        0 => Ok(()),
        code => Err(Exit(u8::try_from(code).unwrap_or(1)).into()),
    }
}

/// The columns of the last `pane=N COLSxROWS` a screen reports.
pub(crate) fn cols(screen: &str) -> Option<String> {
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let pane = |line: &str| {
        // `.*pane=` is greedy: the last `pane=` that fits the pattern wins.
        line.match_indices("pane=")
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .find_map(|(at, _)| {
                let rest = &line[at + 5..];
                let rest = rest[digits(rest)..].strip_prefix(' ')?;
                let width = &rest[..digits(rest)];
                rest[width.len()..]
                    .starts_with('x')
                    .then(|| width.to_owned())
            })
    };
    screen.lines().filter_map(pane).next_back()
}

/// Whether a line of `screen` starts with `prefix` (`grep -q '^prefix'`).
pub(crate) fn shows(screen: &str, prefix: &str) -> bool {
    screen.lines().any(|line| line.starts_with(prefix))
}

/// The `WIDTHxHEIGHT` of every window `sh.phux.rune` has in a sway tree.
pub(crate) fn windows(tree: &serde_json::Value) -> Vec<String> {
    let mut found = Vec::new();
    let mut stack = vec![tree];
    while let Some(value) = stack.pop() {
        if value["app_id"] == "sh.phux.rune" && value["rect"].is_object() {
            found.push(format!(
                "{}x{}",
                value["rect"]["width"], value["rect"]["height"]
            ));
        }
        match value {
            serde_json::Value::Object(object) => stack.extend(object.values().rev()),
            serde_json::Value::Array(items) => stack.extend(items.iter().rev()),
            _ => {}
        }
    }
    found
}

struct Run {
    binary: PathBuf,
    phux: PathBuf,
    socket: PathBuf,
    scratch: PathBuf,
    clean: Clean,
    wl: Clean,
    app: Owned,
}

impl Run {
    fn s(&self, name: &str) -> PathBuf {
        self.scratch.join(name)
    }

    fn screen(&self) -> String {
        let mut command = self.clean.command(&[path(&self.phux)]);
        command
            .arg("--socket")
            .arg(&self.socket)
            .args(["snapshot", SESSION])
            .stderr(Stdio::null());
        command
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    }

    fn has_window(&self) -> bool {
        let Ok(out) = self.wl.command(&["swaymsg", "-t", "get_tree"]).output() else {
            return false;
        };
        serde_json::from_slice(&out.stdout).is_ok_and(|tree| !windows(&tree).is_empty())
    }

    fn cols(&self) -> Option<String> {
        cols(&self.screen())
    }

    /// Poll for up to ten seconds: a hosted runner draws slowly.
    fn until(&mut self, what: &str, mut ready: impl FnMut(&Self) -> bool) -> Result<()> {
        for _ in 0..50 {
            if ready(self) {
                return Ok(());
            }
            if !self.app.alive() {
                return Err(fail(format!(
                    "the app exited: {}",
                    cat(&self.s("wayland-app.log"))
                )));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        let mut grim = self.wl.command(&["grim"]);
        grim.arg(self.s("wayland-failed.png")).stderr(Stdio::null());
        let _ = grim.status();
        Err(fail(what))
    }

    fn until_shows(&mut self, what: &str, prefix: &str) -> Result<()> {
        self.until(what, |run| shows(&run.screen(), prefix))
    }

    /// wtype swaps in its own keymap for each run, and keys sent before a
    /// client has taken the new keymap are lost or misread (other terminals
    /// lose them too). So a throwaway Shift makes the switch and a pause
    /// follows it. Its keycodes are not a real keyboard's either, so chords
    /// here use named keys, which the app matches by name, not position.
    fn keys(&self, args: &[&str]) -> Result<()> {
        let mut command = self.wl.command(&["wtype", "-k", "Shift_L", "-s", "400"]);
        command.args(args);
        checked(command)?;
        std::thread::sleep(Duration::from_millis(300));
        Ok(())
    }

    fn copy(&self, text: &str) -> Result<()> {
        let mut command = self.wl.command(&["wl-copy"]);
        command.stdin(Stdio::piped()).stderr(Stdio::null());
        let mut child = command.spawn().map_err(|e| fail(format!("wl-copy: {e}")))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(text.as_bytes())?;
        }
        match shell_code(child.wait()?) {
            0 => Ok(()),
            code => Err(Exit(u8::try_from(code).unwrap_or(1)).into()),
        }
    }

    fn grim(&self, name: &str) -> Result<()> {
        let mut command = self.wl.command(&["grim"]);
        command.arg(self.s(name));
        checked(command)
    }

    fn new_session(&self, session: &str) -> Result<()> {
        let mut command = self.clean.command(&[path(&self.phux)]);
        command
            .arg("--socket")
            .arg(&self.socket)
            .args(["new", "--json", "-s", session, "--"]);
        // A UTF-8 shell: in the C locale readline eats the bytes of non-ASCII text.
        command
            .args(["/usr/bin/env", "LANG=C.UTF-8", "PS1=$ ", "bash", "--norc"])
            .stdout(Stdio::null());
        checked(command)
    }

    fn pointer(&self, args: &[&str]) -> Result<()> {
        let mut command = self.wl.command(&[path(&std::env::current_exe()?)]);
        command
            .arg("wayland-pointer")
            .args([SIZE.0.to_string(), SIZE.1.to_string()])
            .args(args);
        checked(command)
    }

    fn typing_and_clipboard(&mut self) -> Result<()> {
        // Typing, and text no ASCII keyboard has.
        self.keys(&["echo wl-typed-$((40+2))", "-k", "Return"])?;
        self.until_shows("typed text never reached the terminal", "│wl-typed-42")?;
        self.keys(&["echo é ü ñ 日本語 ✓", "-k", "Return"])?;
        self.until_shows("non-ASCII text did not arrive whole", "│é ü ñ 日本語 ✓")?;

        // Paste from the Wayland clipboard (Shift+Insert).
        self.copy("PASTED-123")?;
        self.keys(&["echo "])?;
        self.keys(&["-M", "shift", "-k", "Insert", "-m", "shift"])?;
        self.keys(&["-k", "Return"])?;
        self.until_shows(
            "paste from the Wayland clipboard did not arrive",
            "│PASTED-123",
        )?;

        // Select with the pointer, copy to the Wayland clipboard (Ctrl+Insert).
        self.keys(&["clear", "-k", "Return"])?;
        self.keys(&["echo COPY-FROM-RUNE", "-k", "Return"])?;
        self.until_shows("the copy line never drew", "│COPY-FROM-RUNE")?;
        self.copy("stale")?;
        // A drag from the first row down across the pane: it starts wide of
        // the sidebar and below the header whatever their exact sizes are,
        // and takes the whole second row with it.
        self.pointer(&[
            "at", "640", "400", "at", "420", "72", "down", "at", "600", "120", "at", "900", "200",
            "at", "1150", "330", "up", "wait", "0.4",
        ])?;
        self.keys(&["-M", "ctrl", "-k", "Insert", "-m", "ctrl"])?;
        self.until("a selection did not reach the Wayland clipboard", |run| {
            let mut paste = run.wl.command(&["wl-paste", "-n"]);
            paste.stderr(Stdio::null());
            paste
                .output()
                .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("COPY-FROM-RUNE"))
        })?;
        self.keys(&["clear", "-k", "Return"])
    }

    /// Fractional scaling: the window follows the output and keeps working.
    fn scaling(&mut self) -> Result<()> {
        let before = self.cols().unwrap_or_default();
        let width: i64 = before.parse().unwrap_or(0);
        self.grim("wayland-scale-1.png")?;
        for scale in ["1.5", "1.25", "1"] {
            checked(
                self.wl
                    .command(&["swaymsg", "-q", "output", "HEADLESS-1", "scale", scale]),
            )?;
            if scale == "1" {
                let what = format!("the terminal did not return to {before} columns at scale 1");
                self.until(&what, |run| run.cols().unwrap_or_default() == before)?;
            } else {
                let what = format!("the terminal did not resize at scale {scale}");
                self.until(&what, |run| {
                    run.cols()
                        .filter(|now| !now.is_empty())
                        .is_some_and(|now| now.parse::<i64>().unwrap_or(0) < width)
                })?;
            }
            self.keys(&[&format!("echo scale-{scale}"), "-k", "Return"])?;
            self.until_shows(
                &format!("typing stopped working at scale {scale}"),
                &format!("│scale-{scale}"),
            )?;
            self.grim(&format!("wayland-scale-{scale}.png"))?;
        }
        Ok(())
    }

    /// An input method: pinyin through fcitx5, composed and committed as
    /// text. The app has to start after the input method, so it is opened
    /// again.
    fn input_method(&mut self) -> Result<bool> {
        let installed = which("fcitx5")
            && which("dbus-run-session")
            && Path::new("/usr/share/fcitx5/addon/pinyin.conf").exists();
        if !installed {
            return Ok(false);
        }
        self.app.stop();
        let ime_session = format!("{SESSION}-ime");
        let config = self.s("home/.config/fcitx5");
        std::fs::create_dir_all(&config)?;
        let profile = [
            "[Groups/0]",
            "Name=Default",
            "Default Layout=us",
            "DefaultIM=pinyin",
            "",
            "[Groups/0/Items/0]",
            "Name=keyboard-us",
            "Layout=",
            "",
            "[Groups/0/Items/1]",
            "Name=pinyin",
            "Layout=",
            "",
            "[GroupOrder]",
            "0=Default",
        ];
        std::fs::write(
            config.join("profile"),
            profile
                .iter()
                .fold(String::new(), |text, line| text + line + "\n"),
        )?;
        self.new_session(&ime_session)?;
        // Keep the helper inside this isolated Wayland environment and private
        // bus. Tracing can change timing: a diagnostic pass is not a claim of repair.
        let mut command = self.wl.command(&["dbus-run-session", "--"]);
        command.arg(std::env::current_exe()?).arg("wayland-ime");
        command
            .args([&self.scratch, &self.binary, &self.phux, &self.socket])
            .arg(&ime_session);
        if !command.status().is_ok_and(|s| s.success()) {
            return Err(fail(
                "the input method run failed; see wayland-ime-stages.log and full logs",
            ));
        }
        Ok(true)
    }
}

/// `sway --version | awk '{print $3}'`.
fn sway_version() -> String {
    let out = Command::new("sway").arg("--version").output();
    let text = out
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    text.lines()
        .map(|l| l.split_whitespace().nth(2).unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The sway display, once it listens: `wayland-*` that is not a lock.
#[expect(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "a socket name, as `find -name` matched it"
)]
fn display(runtime: &Path) -> Option<String> {
    let mut names: Vec<String> = std::fs::read_dir(runtime)
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("wayland-") && !n.ends_with(".lock"))
        .collect();
    names.sort();
    names.into_iter().next()
}

fn ipc(runtime: &Path) -> String {
    let mut found: Vec<PathBuf> = std::fs::read_dir(runtime)
        .map(|entries| entries.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    found.retain(|p| {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        name.starts_with("sway-ipc.") && name.ends_with(".sock")
    });
    found.sort();
    found.first().map(|p| path(p)).unwrap_or_default()
}

/// Run the Wayland qualification against `socket`, leaving evidence in `scratch`.
pub(crate) fn run(binary: &Path, phux: &Path, socket: &Path, scratch: &Path) -> Result<()> {
    use std::os::unix::fs::DirBuilderExt as _;
    let runtime = scratch.join("wl-sway");
    // As qualify: nothing inherited can aim this at a real server or display.
    let clean = Clean::new(&[
        ("HOME", path(&scratch.join("home"))),
        ("PATH", "/usr/bin:/bin".to_owned()),
        ("SHELL", "/bin/sh".to_owned()),
        ("TERM", "dumb".to_owned()),
        ("TMPDIR", path(scratch)),
        ("LANG", "C.UTF-8".to_owned()),
        ("PHUX_PROFILE", "rune-qualify".to_owned()),
        ("RUNE_PREFS_DIR", path(&scratch.join("prefs-wayland"))),
        ("XDG_RUNTIME_DIR", path(&runtime)),
    ]);
    std::fs::DirBuilder::new().mode(0o700).create(&runtime)?;
    std::fs::create_dir_all(scratch.join("prefs-wayland"))?;
    std::fs::write(
        scratch.join("sway.conf"),
        format!(
            "output HEADLESS-1 resolution {}x{} scale 1\n",
            SIZE.0, SIZE.1
        ),
    )?;
    let sway_env = clean.with(&[
        ("WLR_BACKENDS", "headless".to_owned()),
        ("WLR_RENDERER", "pixman".to_owned()),
        ("WLR_LIBINPUT_NO_DEVICES", "1".to_owned()),
    ]);
    let mut sway = sway_env.command(&["sway", "-c", &path(&scratch.join("sway.conf"))]);
    logged(&mut sway, &scratch.join("wayland-sway.log"))?;
    let _sway = Owned::spawn(sway)?;

    let mut found = None;
    for _ in 0..100 {
        found = display(&runtime);
        if found.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let Some(display) = found else {
        return Err(fail(format!(
            "sway never listened: {}",
            cat(&scratch.join("wayland-sway.log"))
        )));
    };
    let wl = clean.with(&[("WAYLAND_DISPLAY", display), ("SWAYSOCK", ipc(&runtime))]);
    let mut run = Run {
        binary: binary.to_path_buf(),
        phux: phux.to_path_buf(),
        socket: socket.to_path_buf(),
        scratch: scratch.to_path_buf(),
        clean,
        wl,
        app: Owned { child: None },
    };
    run.new_session(SESSION)?;
    let mut app = run.wl.command(&[path(binary)]);
    app.arg("--socket").arg(socket).args(["--session", SESSION]);
    logged(&mut app, &scratch.join("wayland-app.log"))?;
    run.app = Owned::spawn(app)?;

    run.until("the window never opened on Wayland", Run::has_window)?;
    run.until_shows("the session's prompt never drew", "│$ ")?;
    std::thread::sleep(Duration::from_secs(1));
    run.typing_and_clipboard()?;
    run.scaling()?;
    let ime = if run.input_method()? {
        ", an input method"
    } else {
        ""
    };
    println!(
        "qualify: wayland: window, typing, clipboard{ime} and scaling hold on sway {}",
        sway_version()
    );
    Ok(())
}

pub(crate) fn main(args: &[String]) -> Result<u8> {
    let [binary, phux, socket, scratch] = args else {
        return Err(anyhow!(USAGE));
    };
    run(
        Path::new(binary),
        Path::new(phux),
        Path::new(socket),
        Path::new(scratch),
    )?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cols_reads_the_last_pane_size_as_sed_does() {
        let screen = "header\n# pane=3 120x40 cursor\nbody pane=1 80x24 and pane=2 90x30\n";
        assert_eq!(cols(screen).as_deref(), Some("90"));
        assert_eq!(cols("pane=7 x9\n").as_deref(), Some(""));
        assert_eq!(cols("no size here\n"), None);
    }

    #[test]
    fn shows_matches_line_starts_only() {
        assert!(shows("x\n│$ \n", "│$ "));
        assert!(!shows("a │$ \n", "│$ "));
    }

    #[test]
    fn windows_finds_the_app_anywhere_in_the_tree() {
        let tree = serde_json::from_str(
            r#"{"nodes":[{"app_id":"other","rect":{"width":1,"height":1}},{"nodes":[{"app_id":"sh.phux.rune","rect":{"width":1280,"height":776}}]}]}"#,
        )
        .unwrap();
        assert_eq!(windows(&tree), ["1280x776"]);
    }
}
