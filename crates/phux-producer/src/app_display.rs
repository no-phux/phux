//! The private display `phux agent app run --headless` gives a Linux app:
//! a headless sway of its own, started before the app and ended after it
//! (`docs/resource-kinds.md#applications`).

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use rustix::process::{Pid, Signal, kill_process};

use super::app_launch::Launched;

/// The size of a private display.
// ponytail: one fixed size; a `--size` flag when an app needs another.
const DISPLAY_SIZE: &str = "1280x800";

/// Run by sway once it listens: writes the display's names to `ready`
/// beside it, atomically.
pub(super) const READY_SH: &str = r#"d=$(dirname "$0")
printf '%s\n%s\n' "$WAYLAND_DISPLAY" "$DISPLAY" > "$d/ready.tmp" && mv "$d/ready.tmp" "$d/ready"
"#;

/// sway's config for a private display in `dir`: one output, Xwayland for
/// X apps, and [`READY_SH`] once it listens.
// ponytail: `dir` goes into the config unquoted; the temp dir has no spaces.
pub(super) fn sway_config(dir: &Path) -> String {
    format!(
        "output * resolution {DISPLAY_SIZE}\nxwayland enable\ndefault_border none\nexec sh {}/ready.sh\n",
        dir.display()
    )
}

/// The display's environment from sway's `ready` file: its Wayland socket,
/// its X display when Xwayland runs, and the runtime directory both live in.
pub(super) fn display_env(ready: &str, runtime: &str) -> Option<Vec<(&'static str, String)>> {
    let mut lines = ready.lines().map(str::trim);
    let wayland = lines.next().filter(|name| !name.is_empty())?;
    let mut env = vec![
        ("WAYLAND_DISPLAY", wayland.to_owned()),
        ("XDG_RUNTIME_DIR", runtime.to_owned()),
    ];
    if let Some(x) = lines.next().filter(|name| !name.is_empty()) {
        env.push(("DISPLAY", x.to_owned()));
    }
    Some(env)
}

/// What would tie a process to the user's own session: removed from the
/// private compositor and from the app run inside it.
pub(super) const USER_SESSION: [&str; 4] = [
    "WAYLAND_DISPLAY",
    "DISPLAY",
    "HYPRLAND_INSTANCE_SIGNATURE",
    "SWAYSOCK",
];

/// Start a private headless sway in `dir`, wait (up to `timeout`) until it
/// listens, then run `argv` inside it.
pub(super) fn start_in_display(
    argv: &[String],
    dir: &Path,
    timeout: Duration,
) -> Result<Launched, String> {
    let (program, rest) = argv.split_first().ok_or("an empty command")?;
    std::fs::create_dir_all(dir)
        .map_err(|err| format!("could not make {}: {err}", dir.display()))?;
    let ready = dir.join("ready");
    let config = dir.join("sway.conf");
    for (path, text) in [
        (&config, sway_config(dir)),
        (&dir.join("ready.sh"), READY_SH.to_owned()),
    ] {
        std::fs::write(path, text)
            .map_err(|err| format!("could not write {}: {err}", path.display()))?;
    }
    let runtime = std::env::var("XDG_RUNTIME_DIR")
        .ok()
        .filter(|dir| !dir.is_empty())
        .unwrap_or_else(|| format!("/run/user/{}", rustix::process::getuid().as_raw()));
    let mut sway = Command::new("sway");
    for key in USER_SESSION {
        sway.env_remove(key);
    }
    // ponytail: the software renderer, so a host without a usable GPU
    // still gets a display; drop it if GL apps need speed.
    let mut sway = sway
        .args(["--config".as_ref(), config.as_os_str()])
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("WLR_BACKENDS", "headless")
        .env("WLR_HEADLESS_OUTPUTS", "1")
        .env("WLR_RENDERER", "pixman")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("could not start sway, which a headless app runs in: {err}"))?;
    let deadline = std::time::Instant::now() + timeout;
    let env = loop {
        if let Some(env) = std::fs::read_to_string(&ready)
            .ok()
            .and_then(|text| display_env(&text, &runtime))
        {
            break env;
        }
        if !matches!(sway.try_wait(), Ok(None)) || std::time::Instant::now() >= deadline {
            end(&mut sway, true);
            let _ = std::fs::remove_dir_all(dir);
            return Err("the private sway display did not start".to_owned());
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut app = Command::new(program);
    for key in USER_SESSION {
        app.env_remove(key);
    }
    let child = match app
        .args(rest)
        .envs(env.iter().cloned())
        .stdin(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(err) => {
            end(&mut sway, true);
            let _ = std::fs::remove_dir_all(dir);
            return Err(format!("could not start {program}: {err}"));
        }
    };
    Ok(Launched {
        pid: child.id(),
        child: Some(child),
        profile: Some(dir.to_owned()),
        mac_name: None,
        display: Some(sway),
        display_env: env,
    })
}

/// `SIGTERM` `child`, wait up to 400 ms, then `SIGKILL` it when `force`.
pub(super) fn end(child: &mut Child, force: bool) {
    if let Some(pid) = i32::try_from(child.id()).ok().and_then(Pid::from_raw) {
        let _ = kill_process(pid, Signal::TERM);
    }
    for _ in 0..20 {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if force {
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::super::app_launch::{Plan, plan};
    use super::*;

    #[test]
    fn a_headless_app_gets_a_private_display_on_linux_only() -> Result<(), String> {
        let plan = plan("gedit", None, true, &["a.txt".into()], "/tmp/d".into());
        if cfg!(target_os = "macos") {
            assert!(plan.is_err_and(|err| err.contains("only a browser")));
        } else {
            let plan = plan?;
            assert_eq!(
                plan,
                Plan::Display {
                    argv: vec!["gedit".into(), "a.txt".into()],
                    dir: "/tmp/d".into()
                }
            );
            assert_eq!(plan.argv(), ["gedit", "a.txt"]);
        }
        Ok(())
    }

    #[test]
    fn the_private_display_announces_itself_once_it_listens()
    -> Result<(), Box<dyn std::error::Error>> {
        let config = sway_config(Path::new("/tmp/phux-app-7"));
        assert!(
            config.contains("output * resolution 1280x800\n"),
            "{config}"
        );
        assert!(config.contains("xwayland enable\n"), "{config}");
        assert!(
            config.ends_with("exec sh /tmp/phux-app-7/ready.sh\n"),
            "{config}"
        );
        // The script runs with sway's environment, names both displays and
        // renames into place so a half-written file is never read.
        let dir = tempfile::tempdir()?;
        let script = dir.path().join("ready.sh");
        std::fs::write(&script, READY_SH)?;
        let status = std::process::Command::new("sh")
            .arg(&script)
            .env("WAYLAND_DISPLAY", "wayland-3")
            .env("DISPLAY", ":2")
            .status()?;
        assert!(status.success());
        let ready = std::fs::read_to_string(dir.path().join("ready"))?;
        assert_eq!(
            display_env(&ready, "/run/user/1000"),
            Some(vec![
                ("WAYLAND_DISPLAY", "wayland-3".to_owned()),
                ("XDG_RUNTIME_DIR", "/run/user/1000".to_owned()),
                ("DISPLAY", ":2".to_owned()),
            ])
        );
        // No Xwayland: Wayland only. Nothing written yet: not ready.
        assert_eq!(
            display_env("wayland-3\n\n", "/r").map(|env| env.len()),
            Some(2)
        );
        assert_eq!(display_env("", "/r"), None);
        Ok(())
    }
}
