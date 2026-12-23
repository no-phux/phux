//! Prove a packaged archive starts, the way a person gets it: unpacked,
//! against a same-source server on a temp socket, with nothing of this
//! machine's phux in reach. Clients refuse older versions, so this is the
//! last place a build that dies at launch can be stopped.
//!
//! ```text
//! cargo xtask qualify ARCHIVE PHUX [EVIDENCE_DIR]
//! ```
//!
//! PHUX is a dev build (`target/debug/phux`). Checks the notices, what the
//! binary links, its version, and that a headless frame shows the session
//! in the desktop and phone forms; on macOS the app also answers its
//! `AppleScript` dictionary (`applescript.json`); on Linux it also opens a real window
//! under Xvfb, under a headless weston (Wayland) where weston is installed,
//! and is typed into, pasted into, copied from and rescaled under a
//! headless sway where sway and its tools are (`qualify-wayland`).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Result, anyhow};

mod applescript;
pub(crate) use applescript::sdef;

use crate::cli::Exit;
use crate::isolated::{
    self, Clean, Owned, absolute, cat, is_socket, logged, poll, serve, shell_code, which,
};

/// What the scratch directory hands to `EVIDENCE_DIR`: its top-level files
/// with these extensions.
pub(crate) const EVIDENCE_EXTENSIONS: &[&str] = &["png", "json", "log"];
const MARKER: &str = "rune-qualification";
/// What the ubuntu-24.04 build host links; see docs/releasing.md.
const GLIBC_FLOOR: &str = "2.39";
const USAGE: &str = "usage: cargo xtask qualify ARCHIVE PHUX [EVIDENCE_DIR]";
const NOTICES: &[&str] = &[
    "LICENSE",
    "NOTICE",
    "THIRD-PARTY-NOTICES.txt",
    "Inter-OFL.txt",
    "JetBrainsMono-OFL.txt",
    "PaperMono-OFL.txt",
    "tmd-LICENSE.txt",
    "tmd-THIRD-PARTY-NOTICES.md",
    "tmd-VERSION.txt",
];

pub(crate) fn fail(message: impl std::fmt::Display) -> anyhow::Error {
    anyhow!(format!("qualify: {message}"))
}

/// The scratch directory (under /tmp: a Unix socket path has to stay
/// short); on drop its evidence is copied out and it is removed.
struct Scratch {
    dir: Option<tempfile::TempDir>,
    evidence: Option<PathBuf>,
}

impl Scratch {
    fn path(&self) -> &Path {
        self.dir
            .as_ref()
            .map_or_else(|| Path::new("/nonexistent"), tempfile::TempDir::path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let Some(evidence) = &self.evidence else {
            return;
        };
        let _ = std::fs::create_dir_all(evidence);
        let Ok(entries) = std::fs::read_dir(self.path()) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let wanted = path
                .extension()
                .is_some_and(|e| EVIDENCE_EXTENSIONS.iter().any(|x| e == *x));
            if wanted && path.is_file() {
                let _ = std::fs::copy(&path, evidence.join(entry.file_name()));
            }
        }
    }
}

/// The checks around one archive.
struct Run<'a> {
    archive: PathBuf,
    phux: PathBuf,
    repo: PathBuf,
    scratch: &'a Path,
    clean: Clean,
}

fn status(mut command: Command) -> Result<i32> {
    let status = command
        .status()
        .map_err(|e| fail(format!("{}: {e}", command.get_program().to_string_lossy())))?;
    Ok(shell_code(status))
}

/// Run to completion; a nonzero status ends the run with it (`set -e`).
fn checked(command: Command) -> Result<()> {
    isolated::checked(command, fail)
}

fn sh<S: AsRef<str>>(argv: &[S]) -> Result<()> {
    let mut command = Command::new(argv[0].as_ref());
    command.args(argv[1..].iter().map(AsRef::as_ref));
    checked(command)
}

fn path(p: &Path) -> String {
    p.display().to_string()
}

impl Run<'_> {
    fn s(&self, name: &str) -> PathBuf {
        self.scratch.join(name)
    }

    /// `ENV=floor bash packaging/check-binary-portability.sh BINARY`.
    fn portable(&self, binary: &Path, floor: (&str, &str)) -> Result<()> {
        let mut command = Command::new("bash");
        command
            .arg(self.repo.join("packaging/check-binary-portability.sh"))
            .arg(binary)
            .env(floor.0, floor.1);
        checked(command)
    }

    /// Unpack; the binary, the notices' directory and the portability floor.
    #[expect(
        clippy::case_sensitive_file_extension_comparisons,
        reason = "as the shell's `case`, which matched case"
    )]
    fn unpack(&self) -> Result<(PathBuf, PathBuf, (&'static str, String))> {
        let unpacked = self.s("unpacked");
        let name = path(&self.archive);
        if name.ends_with(".zip") {
            sh(&["ditto", "-x", "-k", &name, &path(&unpacked)])?;
            // Installed releases unpack this name and no other.
            let app = unpacked.join(crate::package::ARCHIVED_APP);
            if !app.is_dir() {
                return Err(fail(format!(
                    "the zip must hold {}: installed apps cannot update from any other name",
                    crate::package::ARCHIVED_APP
                )));
            }
            let info = path(&app.join("Contents/Info.plist"));
            let out = Command::new("plutil")
                .args(["-extract", "LSMinimumSystemVersion", "raw", &info])
                .output()?;
            if !out.status.success() {
                return Err(Exit(u8::try_from(shell_code(out.status)).unwrap_or(1)).into());
            }
            let floor = String::from_utf8_lossy(&out.stdout)
                .trim_end_matches('\n')
                .to_owned();
            let binary = app.join("Contents/MacOS/phux-rune");
            Ok((
                binary,
                app.join("Contents/Resources"),
                ("PHUX_MACOS_MIN_MAX", floor),
            ))
        } else if name.ends_with(".tar.gz") {
            sh(&["tar", "-xzf", &name, "-C", &path(&unpacked)])?;
            let dirs: Vec<PathBuf> = std::fs::read_dir(&unpacked)?
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir() && !p.is_symlink())
                .collect();
            let [notices] = &dirs[..] else {
                return Err(fail("the archive does not hold exactly one directory"));
            };
            Ok((
                notices.join("phux-rune"),
                notices.clone(),
                ("PHUX_GLIBC_MAX", GLIBC_FLOOR.to_owned()),
            ))
        } else {
            Err(fail(format!("not a release archive: {name}")))
        }
    }

    fn notices(notices: &Path) -> Result<()> {
        for name in NOTICES {
            if !std::fs::metadata(notices.join(name)).is_ok_and(|m| m.len() > 0) {
                return Err(fail(format!("the archive has no {name}")));
            }
        }
        let text = std::fs::read_to_string(notices.join("THIRD-PARTY-NOTICES.txt"))?;
        for crate_name in ["session-view", "opencode-kit"] {
            if !text.contains(crate_name) {
                return Err(fail(format!(
                    "the archive's notices do not name {crate_name}"
                )));
            }
        }
        if !text.contains("@lobehub/icons — Claude, Codex and OpenCode identity marks") {
            return Err(fail("the archive has no identity asset attribution"));
        }
        if !text.contains("Copyright (c) 2023 LobeHub") {
            return Err(fail("the archive has no identity asset copyright"));
        }
        Ok(())
    }

    /// The bundled tmd: present, portable, and rendering Markdown.
    fn viewer(&self, binary: &Path, floor: (&str, &str)) -> Result<()> {
        use std::io::Write as _;
        use std::os::unix::fs::PermissionsExt as _;
        let helper = binary.with_file_name("tmd");
        if !std::fs::metadata(&helper).is_ok_and(|m| m.permissions().mode() & 0o111 != 0) {
            return Err(fail("the archive has no tmd viewer"));
        }
        self.portable(&helper, floor)?;
        let helper_arg = path(&helper);
        let mut command = self.clean.command(&[
            helper_arg.as_str(),
            "--print",
            "--no-images",
            "--plain-headings",
        ]);
        command
            .stdin(std::process::Stdio::piped())
            .stdout(std::fs::File::create(self.s("viewer.txt"))?);
        let mut child = command.spawn().map_err(|e| fail(format!("tmd: {e}")))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(b"**Bundled renderer**\n")?;
        }
        match shell_code(child.wait()?) {
            0 => {}
            code => return Err(Exit(u8::try_from(code).unwrap_or(1)).into()),
        }
        if !std::fs::read_to_string(self.s("viewer.txt"))?
            .lines()
            .any(|l| l == "Bundled renderer")
        {
            return Err(fail("the bundled viewer did not render"));
        }
        Ok(())
    }

    fn version(&self, binary: &Path) -> Result<()> {
        let name = self
            .archive
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let version = name.strip_prefix("phux-rune-").unwrap_or(&name);
        let version = version.strip_suffix("-macos-arm64.zip").unwrap_or(version);
        let version = version
            .rfind("-linux-")
            .map_or(version, |at| &version[..at]);
        let out = self
            .clean
            .command(&[path(binary)])
            .arg("--version")
            .output()?;
        let printed = String::from_utf8_lossy(&out.stdout);
        if printed.trim_end_matches('\n') != format!("phux-rune {version}") {
            return Err(fail(format!("the binary is not version {version}")));
        }
        Ok(())
    }

    fn server(&self, socket: &Path) -> Result<Owned> {
        let log = self.s("server.log");
        serve(&self.clean, &self.phux, socket, MARKER, &log, fail)
    }

    /// A headless frame of `form` that shows the session.
    fn frame(&self, binary: &Path, socket: &Path, phone: bool) -> Result<()> {
        let (stem, size) = if phone {
            ("phone", "393x852")
        } else {
            ("launch", "1100x720")
        };
        let (snap, tree) = (
            self.s(&format!("{stem}.png")),
            self.s(&format!("{stem}.json")),
        );
        let mut command = self.clean.command(&[path(binary)]);
        if phone {
            command.arg("--phone");
        }
        command
            .arg("--socket")
            .arg(socket)
            .args(["--session", MARKER, "--snap"])
            .arg(&snap);
        command
            .arg("--tree")
            .arg(&tree)
            .args(["--realtime", "--at", "3", "--size", size]);
        checked(command)?;
        let (drew, showed) = if phone {
            (
                "the phone form drew no frame",
                format!("the phone form never showed session {MARKER}"),
            )
        } else {
            (
                "no frame was drawn",
                format!("the window never showed session {MARKER}"),
            )
        };
        if !std::fs::metadata(&snap).is_ok_and(|m| m.len() > 0) {
            return Err(fail(drew));
        }
        if !std::fs::read_to_string(&tree)
            .unwrap_or_default()
            .contains(MARKER)
        {
            return Err(fail(showed));
        }
        Ok(())
    }

    /// Headless runs skip the windowing path; still running at the
    /// deadline (timeout's 124) means the window opened and stayed up.
    fn window(
        &self,
        clean: &Clean,
        prefix: &[&str],
        binary: &Path,
        socket: &Path,
        log: &str,
    ) -> Result<i32> {
        let mut argv: Vec<String> = prefix.iter().map(|s| (*s).to_owned()).collect();
        argv.extend([
            "timeout".to_owned(),
            "10".to_owned(),
            path(binary),
            "--socket".to_owned(),
            path(socket),
        ]);
        argv.extend(["--session".to_owned(), MARKER.to_owned()]);
        let mut command = clean.command(&argv);
        logged(&mut command, &self.s(log))?;
        status(command)
    }

    fn linux(&self, binary: &Path, socket: &Path) -> Result<()> {
        if !which("xvfb-run") {
            return Err(fail("Linux qualification needs xvfb-run"));
        }
        // Ubuntu's xvfb-run removes its temporary directory before stopping
        // Xvfb. Own the directory so cleanup runs after the wrapper exits.
        let auth = tempfile::tempdir_in(self.scratch)?;
        let authority = path(&auth.path().join("Xauthority"));
        let code = self.window(
            &self.clean,
            &["xvfb-run", "-a", "-f", &authority],
            binary,
            socket,
            "window.log",
        )?;
        auth.close()?;
        if code != 124 {
            return Err(fail(format!(
                "the window exited {code}: {}",
                cat(&self.s("window.log"))
            )));
        }
        // Wayland is what a Linux desktop (Omarchy's Hyprland) gives Rune, so
        // the window opens there too: a headless weston, with no X display in reach.
        if which("weston") {
            self.weston(binary, socket)?;
        }
        // And is used there: typing, the clipboard both ways, an input
        // method, fractional scaling.
        if ["sway", "wtype", "wl-copy", "grim"]
            .iter()
            .all(|tool| which(tool))
        {
            crate::wayland::qualify::run(binary, &self.phux, socket, self.scratch)?;
        }
        Ok(())
    }

    fn weston(&self, binary: &Path, socket: &Path) -> Result<()> {
        use std::os::unix::fs::DirBuilderExt as _;
        let runtime = self.s("wl");
        std::fs::DirBuilder::new().mode(0o700).create(&runtime)?;
        let mut command = Command::new("weston");
        command
            .args(["--backend=headless", "--socket=qualify", "--idle-time=0"])
            .env("XDG_RUNTIME_DIR", &runtime);
        logged(&mut command, &self.s("weston.log"))?;
        let mut weston = Owned::spawn(command)?;
        let display = runtime.join("qualify");
        if !poll(
            50,
            Duration::from_millis(100),
            || is_socket(&display),
            || Ok(()),
        )? {
            return Err(fail(format!(
                "weston never listened: {}",
                cat(&self.s("weston.log"))
            )));
        }
        let clean = self.clean.with(&[
            ("XDG_RUNTIME_DIR", path(&runtime)),
            ("WAYLAND_DISPLAY", "qualify".to_owned()),
        ]);
        let code = self.window(&clean, &[], binary, socket, "wayland.log")?;
        weston.stop();
        if code != 124 {
            return Err(fail(format!(
                "the Wayland window exited {code}: {}",
                cat(&self.s("wayland.log"))
            )));
        }
        Ok(())
    }

    fn qualify(&self) -> Result<()> {
        for dir in ["home", "prefs", "unpacked"] {
            std::fs::create_dir_all(self.s(dir))?;
        }
        let (binary, notices, (floor_key, floor)) = self.unpack()?;
        let floor = (floor_key, floor.as_str());
        self.portable(&binary, floor)?;
        Self::notices(&notices)?;
        let text = notices.join("THIRD-PARTY-NOTICES.txt");
        crate::engine::noticed(&mut crate::process::System, &text, &binary)?;
        self.viewer(&binary, floor)?;
        self.version(&binary)?;
        let socket = self.s("s");
        let _server = self.server(&socket)?;
        self.frame(&binary, &socket, false)?;
        // The phone form (clients/rune/MOBILE.md) ships in the same binary.
        self.frame(&binary, &socket, true)?;
        if crate::tmd::host().0 == "Linux" {
            self.linux(&binary, &socket)?;
        }
        // The app bundle: Contents/MacOS/phux-rune's third ancestor.
        if let Some(app) = binary
            .ancestors()
            .nth(3)
            .filter(|a| a.ends_with(crate::package::ARCHIVED_APP))
        {
            applescript::check(app, &socket, self.scratch, &self.clean)?;
        }
        Ok(())
    }
}

pub(crate) fn main(args: &[String]) -> Result<u8> {
    let (archive, phux, evidence) = match args {
        [a, p] => (a, p, None),
        [a, p, e] => (a, p, Some(e).filter(|e| !e.is_empty())),
        _ => return Err(anyhow!(USAGE)),
    };
    let archive = absolute(archive)?;
    let phux = absolute(phux)?;
    let evidence = evidence.map(PathBuf::from);
    let scratch = Scratch {
        dir: Some(
            tempfile::Builder::new()
                .prefix("rune-qualify.")
                .tempdir_in("/tmp")?,
        ),
        evidence,
    };
    let root = scratch.path().to_path_buf();
    let clean = Clean::new(&[
        ("HOME", path(&root.join("home"))),
        ("PATH", "/usr/bin:/bin".to_owned()),
        ("SHELL", "/bin/sh".to_owned()),
        ("TERM", "dumb".to_owned()),
        ("TMPDIR", path(&root)),
        ("PHUX_PROFILE", "rune-qualify".to_owned()),
        ("RUNE_PREFS_DIR", path(&root.join("prefs"))),
    ]);
    let run = Run {
        archive,
        phux,
        repo: crate::paths::repo(),
        scratch: &root,
        clean,
    };
    run.qualify()?;
    println!(
        "qualify: {} launched",
        run.archive
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
    );
    Ok(0)
}
