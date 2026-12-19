//! A Ghostty theme file installed with `phux theme install` and selected
//! with `phux theme set` paints the attached TUI's chrome in its colours.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::common::{PtyAttach, ServerGuard};

const WAIT: Duration = Duration::from_secs(20);

/// A dark Ghostty theme, as Ghostty ships them.
const THEME: &str = "\
# A Ghostty theme, as Ghostty ships them.
palette = 0=#1b1f27
palette = 1=#ff6b6b
palette = 2=#7ee787
palette = 3=#f2cc60
palette = 4=#5e9cff
palette = 5=#d2a8ff
palette = 6=#56d4dd
palette = 7=#c9d1d9
palette = 8=#6e7681
palette = 9=#ffa198
palette = 10=#a5f3b0
palette = 11=#f8e3a1
palette = 12=#a5c8ff
palette = 13=#e2c5ff
palette = 14=#a5eef3
palette = 15=#f0f6fc
background = #0b0e14
foreground = #c9d1d9
cursor-color = #f0f6fc
selection-background = #264f78
selection-foreground = #f0f6fc
";

/// `selection-background`, the selected sidebar row's fill. The solver may
/// lift a text colour for contrast, but it keeps a fill as written.
const SELECTION: &str = "48;2;38;79;120";

fn phux(config: &Path, data: &Path, args: &[&str]) -> std::process::Output {
    let output = std::process::Command::new(crate::runner::phux_bin())
        .args(args)
        .env("XDG_CONFIG_HOME", config)
        .env("XDG_DATA_HOME", data)
        .env("PHUX_NO_UPDATE_CHECK", "1")
        .output()
        .expect("run phux");
    assert!(
        output.status.success(),
        "phux {args:?}: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[test]
#[ignore = "spawns a real server and attached PTY client; run in the e2e lane"]
fn an_installed_ghostty_theme_paints_the_chrome() {
    let server = ServerGuard::builder("ghostty-theme")
        .isolated_home()
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .seed_command("exec /bin/sh")
        .start();
    let fixtures = tempfile::tempdir().expect("fixtures");
    let file = fixtures.path().join("Night Owl Test");
    std::fs::write(&file, THEME).expect("theme file");
    let data = fixtures.path().join("data");
    let socket = server.socket.to_str().expect("UTF-8 socket").to_owned();

    let client = PtyAttach::start_with(&server.socket, &[], (100, 30), |config, command| {
        let installed = phux(config, &data, &["theme", "install", file.to_str().unwrap()]);
        let said = String::from_utf8_lossy(&installed.stdout);
        assert!(said.contains("installed night-owl-test (dark)"), "{said}");
        phux(
            config,
            &data,
            &["theme", "set", "night-owl-test", "--socket", &socket],
        );
        let shown = phux(config, &data, &["theme", "show", "night-owl-test"]);
        let shown = String::from_utf8_lossy(&shown.stdout);
        assert!(shown.contains("#5e9cff"), "{shown}");
        command.env("XDG_DATA_HOME", &data);
        // The caller's NO_COLOR takes precedence over the PTY's truecolor capability.
        command.env_remove("NO_COLOR");
        command.env("COLORTERM", "truecolor");
    });
    client.await_painted(&["+ session", "$ "], WAIT);
    let deadline = Instant::now() + WAIT;
    loop {
        let painted = String::from_utf8_lossy(&client.transcript()).into_owned();
        if painted.contains(SELECTION) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "no selection fill in {painted:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}
