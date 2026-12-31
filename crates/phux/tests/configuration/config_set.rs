//! `phux config settings`, `set` and `unset` on a real config file.

use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value;

type Outcome = Result<(), Box<dyn std::error::Error>>;

const MINE: &str = "# my file\n[sidebar]\nposition = \"left\" # by the wall\nwidth = 30   # wide\n\n\
                    [defaults]\n# keep this\nmouse = true\n";

struct Home(tempfile::TempDir);

impl Home {
    fn with(config: &str) -> std::io::Result<Self> {
        let dir = tempfile::tempdir()?;
        std::fs::create_dir_all(dir.path().join("phux"))?;
        std::fs::write(dir.path().join("phux/config.toml"), config)?;
        Ok(Self(dir))
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    fn file(&self) -> std::io::Result<String> {
        std::fs::read_to_string(self.path().join("phux/config.toml"))
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = crate::common::phux_cmd(crate::runner::phux_bin());
        command
            .env("XDG_CONFIG_HOME", self.path())
            .arg("config")
            .args(args)
            .arg("--json");
        command
    }

    /// The exit status and the JSON of `phux config ARGS --json`.
    fn run(&self, args: &[&str]) -> Result<(Option<i32>, Value), Box<dyn std::error::Error>> {
        let out = self.command(args).output()?;
        // A refusal is one JSON document too, on standard error.
        let said = if out.status.success() {
            &out.stdout
        } else {
            &out.stderr
        };
        Ok((out.status.code(), serde_json::from_slice(said)?))
    }
}

#[test]
fn a_set_value_changes_its_own_line_and_nothing_else() -> Outcome {
    let home = Home::with(MINE)?;
    let (status, said) = home.run(&["set", "sidebar.width", "32"])?;
    assert_eq!(status, Some(0), "{said}");
    assert_eq!(said["setting"]["value"], "32");
    assert_eq!(said["setting"]["origin"], "user");
    assert_eq!(said["previous"], "30");
    assert_eq!(said["line"], "width = 32   # wide");
    assert_eq!(home.file()?, MINE.replace("width = 30", "width = 32"));

    // What it printed as the previous value puts the file back.
    home.run(&["set", "sidebar.width", "30"])?;
    assert_eq!(home.file()?, MINE);
    Ok(())
}

/// A 1.x server reads the same file, so when it applies is said all the same.
#[test]
fn a_value_that_2_0_does_not_heed_is_said_to_do_nothing_there() -> Outcome {
    let home = Home::with("")?;
    let nothing = "does nothing with a phux 2.0 server";
    for (args, unheeded) in [
        (&["set", "defaults.cwd-inheritance", "home"][..], true),
        (
            &["set", "defaults.cwd-inheritance", "inherit-focused"],
            false,
        ),
        (&["set", "defaults.window-size", "smallest"], true),
        (&["unset", "defaults.window-size"], false),
        (&["set", "defaults.mouse", "false"], false),
    ] {
        let (_, said) = home.run(args)?;
        let message = said["message"].as_str().unwrap_or_default();
        assert_eq!(message.contains(nothing), unheeded, "{args:?}: {message}");
        let applies = [
            "Run `phux config reload`",
            "Each client applies",
            "The server applies",
        ];
        assert!(
            applies.iter().any(|when| message.starts_with(when)),
            "{args:?}: {message}"
        );
    }
    Ok(())
}

#[test]
fn a_value_that_does_not_fit_changes_nothing() -> Outcome {
    let home = Home::with(MINE)?;
    for (key, value, why) in [
        ("sidebar.width", "wide", "expected an integer between"),
        ("sidebar.width", "-1", "must be between"),
        ("sidebar.position", "up", "expected one of left, right"),
        ("defaults.mouse", "maybe", "expected true or false"),
        ("theme.accent", "#12345", "not a color"),
        ("keybindings.prefix", "C-C-", "keybindings.prefix"),
        ("sidebar.width", "", "phux config unset sidebar.width"),
    ] {
        let (status, said) = home.run(&["set", key, value])?;
        assert_eq!(status, Some(2), "{key} = {value}: {said}");
        let message = said["error"]["message"].as_str().unwrap_or_default();
        assert!(message.contains(why), "{key} = {value}: {message}");
        assert_eq!(home.file()?, MINE, "{key} = {value}");
    }
    Ok(())
}

/// The keys of `[rune]` that the 2.0 desktop app reads.
#[test]
fn the_desktop_apps_settings_are_set_and_taken_back() -> Outcome {
    let mine = "[rune]\nfont-family = [\"JetBrains Mono\", \"Menlo\"]\nline-height = 1.2 # airy\n";
    let home = Home::with(mine)?;
    for (key, value, line) in [
        ("rune.font-size", "22", "font-size = 22"),
        ("rune.line-height", "1.3", "line-height = 1.3 # airy"),
        ("rune.minimum-contrast", "4.5", "minimum-contrast = 4.5"),
        ("rune.copy-on-select", "on", "copy-on-select = true"),
        ("rune.option-as-meta", "left", "option-as-meta = \"left\""),
        ("rune.cursor-blink", "off", "cursor-blink = \"off\""),
        ("rune.font-family", "Menlo", "font-family = \"Menlo\""),
        ("rune.bold-is-bright", "true", "bold-is-bright = true"),
        ("rune.ground", "gradient", "ground = \"gradient\""),
        (
            "rune.ground-image",
            "~/dusk.jpg",
            "ground-image = \"~/dusk.jpg\"",
        ),
        ("rune.glass", "40", "glass = 40"),
        (
            "rune.new-window-screen",
            "main",
            "new-window-screen = \"main\"",
        ),
        ("rune.activity.bell.sound", "Glass", "sound = \"Glass\""),
        ("rune.activity.blocked.sound", "on", "sound = true"),
        (
            "rune.activity.failed.sound",
            "~/ding.wav",
            "sound = \"~/ding.wav\"",
        ),
        ("rune.activity.done.sound", "false", "sound = false"),
    ] {
        let (status, said) = home.run(&["set", key, value])?;
        assert_eq!(status, Some(0), "{key}: {said}");
        assert_eq!(said["line"], line, "{key}");
        let shown = if value == "on" { "true" } else { value };
        assert_eq!(said["setting"]["value"], shown, "{key}");
        assert_eq!(said["setting"]["origin"], "user", "{key}");
        assert_eq!(said["message"], "The desktop app applies it by itself.");
        if key == "rune.font-family" {
            assert_eq!(said["previous"], "JetBrains Mono, Menlo");
        }
    }
    let before = home.file()?;
    for (key, value, why) in [
        ("rune.font-size", "4", "must be between 8 and 32"),
        ("rune.line-height", "wide", "expected a number between"),
        ("rune.glass", "101", "must be between 0 and 100"),
        (
            "rune.cursor-style",
            "beam",
            "expected one of program, block",
        ),
    ] {
        let (status, said) = home.run(&["set", key, value])?;
        assert_eq!(status, Some(2), "{key}: {said}");
        let message = said["error"]["message"].as_str().unwrap_or_default();
        assert!(message.contains(why), "{key}: {message}");
    }
    assert_eq!(home.file()?, before);
    let (_, said) = home.run(&["unset", "rune.font-size"])?;
    assert_eq!(said["setting"]["origin"], "default");
    assert!(!home.file()?.contains("font-size"));
    Ok(())
}

#[test]
fn an_unknown_setting_is_refused_with_the_near_one() -> Outcome {
    let home = Home::with(MINE)?;
    for args in [
        &["set", "sidebar.widht", "3"][..],
        &["unset", "sidebar.widht"],
    ] {
        let (status, said) = home.run(args)?;
        assert_eq!(status, Some(2), "{said}");
        let message = said["error"]["message"].as_str().unwrap_or_default();
        assert!(
            message.contains("did you mean `sidebar.width`?"),
            "{message}"
        );
    }
    assert_eq!(home.file()?, MINE);
    Ok(())
}

#[test]
fn the_users_file_wins_over_a_layer_and_unset_names_the_layer() -> Outcome {
    let home = Home::with("extends = [\"team.toml\"]\n")?;
    let team = home.path().join("phux/team.toml");
    std::fs::write(&team, "[sidebar]\nwidth = 40\n")?;

    let (_, said) = home.run(&["set", "sidebar.width", "32"])?;
    assert_eq!(said["setting"]["value"], "32");
    assert_eq!(said["setting"]["origin"], "user");

    let (_, said) = home.run(&["unset", "sidebar.width"])?;
    assert_eq!(said["previous"], "32");
    assert_eq!(said["setting"]["value"], "40");
    assert_eq!(said["setting"]["origin"], "extends");
    assert!(
        said["setting"]["layer"]
            .as_str()
            .is_some_and(|layer| layer.ends_with("team.toml")),
        "{said}"
    );
    assert_eq!(std::fs::read_to_string(team)?, "[sidebar]\nwidth = 40\n");
    Ok(())
}

#[test]
fn writers_at_the_same_time_lose_no_change() -> Outcome {
    let home = Home::with(MINE)?;
    let edits = [
        ("sidebar.width", "33"),
        ("sidebar.position", "right"),
        ("defaults.mouse", "false"),
        ("defaults.history-limit", "4000"),
        ("status.position", "top"),
        ("theme.accent", "cyan"),
    ];
    let set = |key: &'static str, value: &str| {
        let mut writer = home.command(&["set", key, value]);
        writer.stdout(Stdio::null()).stderr(Stdio::piped()).spawn()
    };
    let mut writers = Vec::new();
    for (key, value) in edits {
        writers.push((key, value, set(key, value)?));
    }
    let mut again = 0;
    while let Some((key, value, writer)) = writers.pop() {
        let ended = writer.wait_with_output()?;
        if !ended.status.success() {
            // Who had to wait too long for the others is told to do it again.
            let said = String::from_utf8(ended.stderr)?;
            assert!(said.contains("config is busy"), "{key}: {said}");
            again += 1;
            assert!(again <= 60, "nobody ever gets the file: {said}");
            writers.push((key, value, set(key, value)?));
        }
    }
    let (_, all) = home.run(&["settings"])?;
    let rows = all["settings"].as_array().ok_or("no settings")?;
    for (key, value) in edits {
        let row = rows.iter().find(|row| row["key"] == key).ok_or(key)?;
        assert_eq!(row["value"], value, "{key}");
        assert_eq!(row["origin"], "user", "{key}");
    }
    assert!(home.file()?.contains("# keep this"));
    Ok(())
}

#[test]
fn settings_lists_what_an_editor_needs() -> Outcome {
    let home = Home::with("")?;
    let (status, all) = home.run(&["settings"])?;
    assert_eq!(status, Some(0));
    let rows = all["settings"].as_array().ok_or("no settings")?;
    let row = |key: &str| rows.iter().find(|row| row["key"] == key);

    let position = row("sidebar.position").ok_or("sidebar.position")?;
    assert_eq!(position["kind"], "choice");
    assert_eq!(position["choices"], serde_json::json!(["left", "right"]));
    assert_eq!(position["origin"], "default");
    assert_eq!(position["value"], position["default"]);

    let width = row("sidebar.width").ok_or("sidebar.width")?;
    assert!(width["min"].is_i64() && width["max"].is_i64(), "{width}");

    let accent = row("theme.accent").ok_or("theme.accent")?;
    assert_eq!(accent["kind"], "color");
    assert!(accent["value"].is_string(), "{accent}");
    Ok(())
}
