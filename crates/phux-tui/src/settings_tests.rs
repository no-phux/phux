use super::*;
use phux_config::keybind::{Feed, parse_chord};

/// Write `contents` as a config file inside a fresh temp dir and
/// return `(dir_guard, config_path)`.
fn config_file(contents: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    std::fs::write(&path, contents).expect("write config");
    (dir, path)
}

fn parse(toml: &str) -> Config {
    phux_config::parse_with_defaults(toml, Path::new("test.toml")).expect("config parses")
}

#[test]
fn strict_load_applies_keybinding_and_theme_changes() {
    let (_dir, path) = config_file(
        r##"
        [keybindings.prefix-table]
        X = "kill-pane"

        [theme]
        accent = "#ff0000"
        "##,
    );
    let new = TuiSettings::load_strict(&path).expect("valid config reloads");
    let kb = new.keybindings;
    assert!(
        kb.prefix_table.contains_key("X"),
        "reload must pick up the new prefix-table binding",
    );
    assert_eq!(
        new.theme.accent,
        ratatui::style::Color::Rgb(0xff, 0, 0),
        "reload must pick up the new theme accent",
    );
    // The resolver is built from the same snapshot: the new chord
    // resolves (prefix, then X) to the bound action.
    let mut resolver = new.resolver;
    let prefix = parse_chord(&kb.prefix).expect("prefix parses");
    assert_eq!(resolver.feed(prefix), Feed::Partial);
    match resolver.feed(parse_chord("X").expect("chord parses")) {
        Feed::Resolved(ra) => assert_eq!(ra.action, "kill-pane"),
        other => panic!("expected the reloaded binding to resolve, got {other:?}"),
    }
}

/// The row allocator's own default must track the schema default, or a
/// painter built without a live config (a test, a capture) would lay a
/// different line than the glass.
#[test]
fn agents_share_default_matches_the_schema() {
    assert_eq!(
        crate::render::chrome::sidebar::DEFAULT_AGENTS_SHARE,
        phux_config::Config::default().sidebar.agents_share
    );
}

#[test]
fn strict_load_reads_which_key_and_sidebar_knobs() {
    let (_dir, path) = config_file(
        r#"
        [keybindings]
        which-key = false
        which-key-delay-ms = 250

        [sidebar]
        enabled = true
        width = 33
        position = "right"

        [defaults]
        mouse = false
        "#,
    );
    let new = TuiSettings::load_strict(&path).expect("valid config reloads");
    assert!(!new.which_key.enabled);
    assert_eq!(new.which_key.delay, Duration::from_millis(250));
    assert_eq!(
        new.sidebar,
        SidebarSettings {
            enabled: true,
            rail: true,
            width: 33,
            edge: SidebarEdge::Right,
            agents_share: 50,
        }
    );
    assert!(!new.mouse_capture);
}

#[test]
fn reload_keeps_lua_bindings_until_the_whole_file_loads() -> Result<(), Box<dyn std::error::Error>>
{
    let (dir, path) = config_file("");
    let init = dir.path().join("init.lua");
    std::fs::write(&init, "rex.bind('ctrl+g', 'pane.zoom')")?;
    let mut settings = TuiSettings::load_strict(&path)?;
    let generation = settings.catalog.generation;
    assert!(settings.keybindings.global.contains_key("C-g"));
    for broken in ["error('stopped', 0)", "rex.mode('Bad')"] {
        std::fs::write(&init, broken)?;
        let err = settings
            .reload_in_place(&path)
            .err()
            .ok_or("accepted broken Lua")?;
        assert!(err.starts_with("Lua:"), "{err}");
        assert_eq!(settings.catalog.generation, generation);
        assert!(settings.keybindings.global.contains_key("C-g"));
    }
    std::fs::write(&init, "rex.bind('ctrl+h', 'pane.zoom')")?;
    settings.reload_in_place(&path)?;
    assert!(settings.keybindings.global.contains_key("C-h"));
    assert!(!settings.keybindings.global.contains_key("C-g"));
    Ok(())
}

#[test]
fn failed_reload_keeps_previous_settings() {
    // Seed "previous" state clearly distinguishable from defaults.
    let mut settings = TuiSettings::tolerant_from(&parse(
        r"
        [keybindings]
        which-key-delay-ms = 123
        [sidebar]
        width = 41
        ",
    ));
    settings.theme = Theme {
        accent: ratatui::style::Color::Rgb(1, 2, 3),
        ..Theme::default()
    };
    settings.chrome = ChromeBreakpoints {
        compact_cols: 99,
        ..ChromeBreakpoints::DEFAULT
    };
    let old_theme = settings.theme;
    let old_bindings = settings.keybindings.clone();
    let old_chrome = settings.chrome;

    let (_dir, path) = config_file("this is [not valid toml");
    let err = settings
        .reload_in_place(&path)
        .expect_err("malformed TOML must fail the reload");
    assert!(!err.is_empty(), "error message must be surfaceable");

    // Every slot is exactly as it was: nothing half-applied.
    assert_eq!(settings.keybindings, old_bindings);
    let prefix = parse_chord(&settings.keybindings.prefix).expect("prefix");
    assert_eq!(settings.resolver.feed(prefix), Feed::Partial);
    assert!(matches!(
        settings.resolver.feed(parse_chord("d").expect("detach chord")),
        Feed::Resolved(action) if action.action == "detach"
    ));
    assert_eq!(settings.theme, old_theme);
    assert_eq!(
        settings.chrome, old_chrome,
        "breakpoints must not be half-applied"
    );
    assert_eq!(settings.which_key.delay, Duration::from_millis(123));
    assert_eq!(settings.sidebar.width, 41);
}

/// Reloading a file that binds `c` to a misspelled action must not
/// replace the working `new-tab` binding with one that does nothing:
/// the reload is refused, the toast names the binding and the fix, and
/// the previous bindings stay.
#[test]
fn reload_refuses_an_unknown_action_and_keeps_the_working_binding() {
    let mut settings = TuiSettings::tolerant_from(&parse(""));
    let (_dir, path) = config_file(
        r#"
        [keybindings.prefix-table]
        c = "new-windoww"
        "#,
    );
    let err = settings
        .reload_in_place(&path)
        .expect_err("an unknown action must fail the reload");
    assert_eq!(
        err,
        "keybinding \"c\": unknown action `new-windoww` (did you mean `new-tab`?)"
    );
    let mut resolver = settings.resolver;
    assert_eq!(
        resolver.feed(parse_chord("C-a").expect("prefix parses")),
        Feed::Partial
    );
    match resolver.feed(parse_chord("c").expect("chord parses")) {
        Feed::Resolved(action) => assert_eq!(action.action, "new-tab"),
        other => panic!("the shipped binding must survive, got {other:?}"),
    }
}

#[test]
fn strict_build_rejects_a_bad_binding_that_the_tolerant_build_degrades() {
    let cfg = parse(
        r#"
        [keybindings.prefix-table]
        "q-" = "kill-pane"
        d = "detach"
        "#,
    );
    let err = TuiSettings::strict_from(&cfg).expect_err("strict rejects the malformed chord");
    assert!(!err.is_empty());

    let tolerant = TuiSettings::tolerant_from(&cfg);
    // The lenient resolver survives, and the bar row names the chord.
    let mut resolver = tolerant.resolver;
    let prefix = parse_chord("C-a").expect("prefix parses");
    assert_eq!(resolver.feed(prefix), Feed::Partial);
    assert!(matches!(
        resolver.feed(parse_chord("d").expect("chord parses")),
        Feed::Resolved(_)
    ));
    let bar = tolerant.status_bar.expect("error-line painter present");
    assert!(bar.is_error_line(), "the diagnostic takes the bar row");
}

#[test]
fn adopt_reload_leaves_attach_time_settings_alone() {
    let mut settings = TuiSettings::tolerant_from(&parse(
        r"
        [sidebar]
        width = 41
        [defaults]
        mouse = false
        ",
    ));
    let new = TuiSettings::strict_from(&parse(
        r##"
        [sidebar]
        width = 12
        [defaults]
        mouse = true
        [theme]
        accent = "#010203"
        "##,
    ))
    .expect("valid");
    settings.adopt_reload(new);
    assert_eq!(settings.theme.accent, ratatui::style::Color::Rgb(1, 2, 3));
    assert_eq!(
        settings.sidebar.width, 41,
        "sidebar geometry is attach-time"
    );
    assert!(!settings.mouse_capture, "mouse capture is attach-time");
}

/// `[update] check = false` keeps the background release check and its
/// toast off, at attach and after a reload.
#[test]
fn update_check_false_turns_the_release_check_off() {
    let off = parse("[update]\ncheck = false\n");
    assert!(!off.update.check);
    assert!(!TuiSettings::tolerant_from(&off).update_check);
    let mut settings = TuiSettings::tolerant_from(&parse(""));
    settings.adopt_reload(TuiSettings::tolerant_from(&off));
    assert!(!settings.update_check, "a reload turns it off too");
    assert!(
        crate::attach::update_notice::take_pending_notice(settings.update_check).is_none(),
        "off shows no toast, even from a cached answer"
    );
}

/// A config that does not load at all (here a TOML syntax error and an
/// unknown key) must still leave the shipped keys working, so the user can
/// at least detach, with the load error held on the bar row.
#[test]
fn a_config_that_does_not_load_keeps_the_shipped_keys_and_shows_the_error() {
    for broken in ["this is [not valid toml", "[sidebar]\nenabledd = true\n"] {
        let (_dir, path) = config_file(broken);
        let err = phux_config::loader::load_from(&path).expect_err("the file must not load");
        let settings = TuiSettings::without_config(&err);

        let kb = settings.keybindings;
        assert_eq!(kb.prefix, "C-a", "the shipped prefix survives {broken:?}");
        let mut resolver = settings.resolver;
        assert_eq!(
            resolver.feed(parse_chord("C-a").expect("prefix parses")),
            Feed::Partial
        );
        match resolver.feed(parse_chord("d").expect("chord parses")) {
            Feed::Resolved(action) => assert_eq!(action.action, "detach"),
            other => panic!("C-a d must detach on a broken config, got {other:?}"),
        }
        let bar = settings.status_bar.expect("error line present");
        assert!(bar.is_error_line(), "the load error takes the bar row");
        assert!(settings.mouse_capture);
    }
}

#[test]
fn a_focused_satellite_wears_its_host_theme_and_leaving_reverts() {
    let cfg = parse(
        r##"
[theme]
accent = "#ff9e64"

[[remote]]
name = "prod"
endpoint = "quic://prod:8788"
theme = "no-such-theme"
"##,
    );
    assert!(cfg.any_host_theme());
    // Not attached anywhere and nothing focused: the global theme builds.
    assert_eq!(*viewed_theme(&cfg), cfg.theme);
    assert!(TuiSettings::strict_from(&cfg).is_ok());

    assert!(crate::attach::hosts::focus_satellite(Some("prod")));
    let worn = viewed_theme(&cfg);
    assert_eq!(
        worn.selection(),
        phux_config::theme::ThemeSelection::Name("no-such-theme")
    );
    assert_eq!(
        worn.slots.get("accent").map(String::as_str),
        Some("#ff9e64")
    );
    // The build resolves the host's theme, so the missing one refuses.
    assert!(TuiSettings::strict_from(&cfg).is_err());

    assert!(crate::attach::hosts::focus_satellite(None));
    assert_eq!(*viewed_theme(&cfg), cfg.theme);
    assert!(TuiSettings::strict_from(&cfg).is_ok());
}
