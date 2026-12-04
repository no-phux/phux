//! Film the themes demo headless: a dev server on a temp socket, a scratch
//! HOME with a Ghostty config to import, and the window driven by
//! demo/themes.json into one video. Nothing of this machine's phux is in reach.
//!
//! ```text
//! cargo xtask demo PHUX [OUT_DIR]
//! ```
//!
//! PHUX is a dev build (`target/debug/phux`). Needs ffmpeg. Writes
//! `OUT_DIR/themes.mp4` and a `themes.png` poster (default: `clients/rune/demo`).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Result, anyhow};

use crate::cli::Exit;
use crate::isolated::{Clean, Owned, absolute, cat, is_socket, logged, poll, shell_code, which};

const USAGE: &str = "usage: cargo xtask demo PHUX [OUT_DIR]";

/// The config the Ghostty tile imports: Kanagawa Dragon's colours.
const GHOSTTY: &str = "\
background = #181616
foreground = #c5c9c5
cursor-color = #c5c9c5
palette = 0=#0d0c0c
palette = 1=#c4746e
palette = 2=#8a9a7b
palette = 3=#c4b28a
palette = 4=#8ba4b0
palette = 5=#a292a3
palette = 6=#8ea4a2
palette = 7=#c8c093
palette = 8=#a6a69c
palette = 9=#e46876
palette = 10=#87a987
palette = 11=#e6c384
palette = 12=#7fb4ca
palette = 13=#938aa9
palette = 14=#7aa89f
palette = 15=#c5c9c5
";

/// The shell the demo types into: a short prompt and one command that shows
/// the repo's log and the sixteen colours.
const ZSHRC: &str = r#"PROMPT='%F{blue}phux%f %F{magenta}❯%f '
showcase() {
    cd "$PHUX_DEMO_REPO" && clear
    git log --oneline --color=always -8
    printf '\n'
    for i in 1 2 3 4 5 6; do printf "\e[3${i}m██████\e[9${i}m██████  "; done
    printf '\e[0m\n\n'
}
"#;

fn fail(message: impl std::fmt::Display) -> anyhow::Error {
    anyhow!(format!("demo: {message}"))
}

fn checked(mut command: Command) -> Result<()> {
    let status = command
        .status()
        .map_err(|e| fail(format!("{}: {e}", command.get_program().to_string_lossy())))?;
    match shell_code(status) {
        0 => Ok(()),
        code => Err(Exit(u8::try_from(code).unwrap_or(1)).into()),
    }
}

pub(crate) fn main(args: &[String]) -> Result<u8> {
    let (phux, out) = match args {
        [phux] => (phux, None),
        [phux, out] => (phux, Some(out).filter(|o| !o.is_empty())),
        _ => return Err(anyhow!(USAGE)),
    };
    let phux = absolute(phux)?;
    let here = crate::paths::rune().canonicalize()?;
    let repo = crate::paths::repo();
    let out = out.map_or_else(|| here.join("demo"), PathBuf::from);
    std::fs::create_dir_all(&out)?;
    let out = out.canonicalize()?;
    let binary = here.join("target/debug/phux-rune");
    if !is_executable(&binary) {
        let mut cargo = Command::new("cargo");
        cargo.args(["build", "--locked"]).current_dir(&here);
        checked(cargo)?;
    }
    if !which("ffmpeg") {
        return Err(fail("needs ffmpeg"));
    }

    // Under /tmp: a Unix socket path has to stay short.
    let scratch = tempfile::Builder::new()
        .prefix("rune-demo.")
        .tempdir_in("/tmp")?;
    let root = scratch.path();
    std::fs::create_dir_all(root.join("home/.config/ghostty"))?;
    std::fs::create_dir_all(root.join("prefs"))?;
    std::fs::write(root.join("home/.config/ghostty/config"), GHOSTTY)?;
    std::fs::write(root.join("home/.zshrc"), ZSHRC)?;
    let path = |p: &Path| p.display().to_string();
    let clean = Clean::new(&[
        ("HOME", path(&root.join("home"))),
        ("PATH", "/usr/bin:/bin:/opt/homebrew/bin".to_owned()),
        ("SHELL", "/bin/zsh".to_owned()),
        ("TERM", "xterm-256color".to_owned()),
        ("TMPDIR", path(root)),
        ("PHUX_PROFILE", "rune-demo".to_owned()),
        ("RUNE_PREFS_DIR", path(&root.join("prefs"))),
        ("PHUX_DEMO_REPO", path(&repo)),
    ]);

    let socket = root.join("s");
    let mut server = clean.command(&[path(&phux)]);
    server
        .arg("--socket")
        .arg(&socket)
        .args(["server", "--session", "demo"]);
    logged(&mut server, &root.join("server.log"))?;
    let mut server = Owned::spawn(server)?;
    let log = root.join("server.log");
    let listening = poll(
        150,
        Duration::from_millis(100),
        || is_socket(&socket),
        || {
            if server.alive() {
                Ok(())
            } else {
                Err(fail(format!("the server exited: {}", cat(&log))))
            }
        },
    )?;
    if !listening {
        return Err(fail("the server never listened"));
    }

    let script = path(&here.join("demo/themes.json"));
    let window = |tail: &[String]| {
        let mut command = clean.command(&[path(&binary)]);
        command
            .arg("--socket")
            .arg(&socket)
            .args(["--session", "demo", "--script", &script]);
        command
            .args(["--size", "1280x800", "--scale", "2"])
            .args(tail);
        checked(command)
    };
    let video = path(&out.join("themes.mp4"));
    window(
        &[
            "--keys",
            "bottom-right",
            "--pointer",
            "--duration",
            "auto",
            "--video",
            &video,
        ]
        .map(str::to_owned),
    )?;
    window(
        &[
            "--at",
            "mark:settings+1.5",
            "--snap",
            &path(&out.join("themes.png")),
        ]
        .map(str::to_owned),
    )?;
    server.stop();
    println!("demo: {video}");
    Ok(0)
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}
