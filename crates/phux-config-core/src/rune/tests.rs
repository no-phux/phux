use super::*;

#[test]
fn a_table_round_trips_and_unset_keys_stay_out() {
    let cfg = RuneCfg {
        theme: Some("nord".into()),
        font_size: Some(14.0),
        copy_on_select: Some(true),
        ..RuneCfg::default()
    };
    let text = cfg.to_toml();
    assert_eq!(
        text,
        "[rune]\ntheme = \"nord\"\nfont-size = 14.0\ncopy-on-select = true\n"
    );
    let parsed = crate::loader::parse_client(&text, std::path::Path::new("config.toml"));
    assert_eq!(parsed.expect("parses").rune, cfg);
    let quick = "[rune]\nquick-terminal-size = 0.5\nquick-terminal-edge = \"bottom\"\n";
    let parsed = crate::loader::parse_client(quick, std::path::Path::new("config.toml"));
    let rune = parsed.expect("parses").rune;
    assert_eq!(rune.quick_terminal_size, Some(0.5));
    assert_eq!(rune.quick_terminal_edge, Some(QuickTerminalEdge::Bottom));
    let listed = "[rune]\nfont-family = [\"Berkeley Mono\", \"Symbols Nerd Font\"]\n";
    let parsed = crate::loader::parse_client(listed, std::path::Path::new("config.toml"));
    let family = parsed.expect("parses").rune.font_family;
    assert_eq!(family.as_deref(), Some("Berkeley Mono, Symbols Nerd Font"));
    let bars = "[rune]\ntab-bar = \"bottom\"\ntitle-bar = \"hidden\"\n";
    let rune = crate::loader::parse_client(bars, std::path::Path::new("config.toml"));
    let rune = rune.expect("parses").rune;
    assert_eq!(
        (rune.tab_bar, rune.title_bar),
        (Some(TabBar::Bottom), Some(TitleBar::Hidden))
    );
    let look = "[rune]\nglass = 40\nsidebar-width = 300\n";
    let rune = crate::loader::parse_client(look, std::path::Path::new("config.toml"));
    let rune = rune.expect("parses").rune;
    assert_eq!((rune.glass, rune.sidebar_width), (Some(40), Some(300.0)));
    let pointer = "[rune]\nsmooth-scroll = false\ntrackpad-gestures = false\n";
    let rune = crate::loader::parse_client(pointer, std::path::Path::new("config.toml"));
    let rune = rune.expect("parses").rune;
    assert_eq!(
        (rune.smooth_scroll, rune.trackpad_gestures),
        (Some(false), Some(false))
    );
    let motion = "[rune]\nmotion = \"snappy\"\n";
    let motion = crate::loader::parse_client(motion, std::path::Path::new("config.toml"));
    assert_eq!(
        motion.expect("parses").rune.motion,
        Some(MotionStyle::Snappy)
    );
    let auto = "[rune]\ntab-bar = \"auto\"\n";
    let auto = crate::loader::parse_client(auto, std::path::Path::new("config.toml"));
    assert_eq!(auto.expect("parses").rune.tab_bar, Some(TabBar::Auto));
    let mac =
        "[rune]\nquick-terminal-private = false\nmenu-bar-icon = true\nsecure-input = false\n";
    let rune = crate::loader::parse_client(mac, std::path::Path::new("config.toml"));
    let rune = rune.expect("parses").rune;
    assert_eq!(
        (
            rune.quick_terminal_private,
            rune.menu_bar_icon,
            rune.secure_input
        ),
        (Some(false), Some(true), Some(false))
    );
    let sideways = "[rune]\nquick-terminal-edge = \"left\"\n";
    assert!(crate::loader::parse_client(sideways, std::path::Path::new("c.toml")).is_err());
}

#[test]
fn option_as_meta_is_a_choice_and_the_old_switch_still_reads()
-> Result<(), Box<dyn std::error::Error>> {
    for (written, keys) in [
        ("true", OptionAsMeta::Both),
        ("false", OptionAsMeta::Off),
        ("\"left\"", OptionAsMeta::Left),
        ("\"right\"", OptionAsMeta::Right),
        ("\"both\"", OptionAsMeta::Both),
        ("\"off\"", OptionAsMeta::Off),
    ] {
        let text = format!("[rune]\noption-as-meta = {written}\n");
        let rune = crate::loader::parse_client(&text, std::path::Path::new("config.toml"))?.rune;
        assert_eq!(rune.option_as_meta, Some(keys), "{written}");
    }
    let left = RuneCfg {
        option_as_meta: Some(OptionAsMeta::Left),
        ..RuneCfg::default()
    };
    assert_eq!(left.to_toml(), "[rune]\noption-as-meta = \"left\"\n");
    let wrong = "[rune]\noption-as-meta = \"middle\"\n";
    assert!(crate::loader::parse_client(wrong, std::path::Path::new("c.toml")).is_err());
    assert!(OptionAsMeta::Left.sends_meta(true, false));
    assert!(!OptionAsMeta::Left.sends_meta(false, true));
    assert!(OptionAsMeta::Right.sends_meta(false, true));
    assert!(OptionAsMeta::Both.sends_meta(false, false));
    assert!(!OptionAsMeta::Off.sends_meta(true, true));
    Ok(())
}

#[test]
fn keys_hold_chords_sequences_and_modes() {
    let keyed = "[rune.keys]\n\"cmd+d\" = \"none\"\n";
    let parsed = crate::loader::parse_client(keyed, std::path::Path::new("config.toml"));
    assert_eq!(parsed.expect("parses").rune.keys["cmd+d"], "none");
    let moded = "[rune]\nwhich-key-delay-ms = 250\n[rune.keys]\n\"ctrl+b>r\" = \"enter-mode:resize\"\n\
                 [rune.keys.modes.resize]\nleft = \"resize-left\"\n";
    let rune = crate::loader::parse_client(moded, std::path::Path::new("config.toml"));
    let rune = rune.expect("parses").rune;
    assert_eq!(rune.which_key_delay_ms, Some(250));
    assert_eq!(rune.keys["ctrl+b>r"], "enter-mode:resize");
    assert_eq!(rune.keys.modes["resize"]["left"], "resize-left");
    assert!(!rune.keys.contains_key("modes"), "a mode is not a chord");
    let text = rune.to_toml();
    let again = crate::loader::parse_client(&text, std::path::Path::new("config.toml"));
    assert_eq!(again.expect("round trips").rune, rune, "{text}");
}

#[test]
fn the_terminal_keys_parse_and_round_trip() {
    let terminal = "[rune]\nminimum-contrast = 3.0\npadding-color = \"always\"\n\
                    cursor-style = \"bar\"\ncursor-blink = \"fast\"\nline-height = 1.5\n\
                    font-weight = 300\nfont-features = [\"zero\", \"cv02 1\"]\n\
                    extended-palette = false\ndisplay-p3 = true\ncell-width = 0.05\n";
    let rune = crate::loader::parse_client(terminal, std::path::Path::new("config.toml"));
    let rune = rune.expect("parses").rune;
    assert_eq!(rune.minimum_contrast, Some(3.0));
    assert_eq!(rune.padding_color, Some(PaddingColor::Always));
    assert_eq!(rune.cursor_style, Some(CursorShape::Bar));
    assert_eq!(
        rune.cursor_blink,
        Some(CursorBlink::Speed(BlinkSpeed::Fast))
    );
    assert_eq!((rune.line_height, rune.cell_width), (Some(1.5), Some(0.05)));
    assert_eq!(rune.font_weight, Some(300));
    assert_eq!(rune.font_features.as_deref(), Some("zero, cv02 1"));
    assert_eq!(
        (rune.extended_palette, rune.display_p3),
        (Some(false), Some(true))
    );
    let millis = "[rune]\ncursor-blink = 450\n";
    let rune = crate::loader::parse_client(millis, std::path::Path::new("config.toml"));
    assert_eq!(
        rune.expect("parses").rune.cursor_blink,
        Some(CursorBlink::Millis(450))
    );
    let round = RuneCfg {
        cursor_blink: Some(CursorBlink::Millis(450)),
        padding_color: Some(PaddingColor::Off),
        ..RuneCfg::default()
    };
    let parsed = crate::loader::parse_client(&round.to_toml(), std::path::Path::new("c.toml"));
    assert_eq!(parsed.expect("parses").rune, round);
}

#[test]
fn the_cursor_look_keys_parse() -> Result<(), Box<dyn std::error::Error>> {
    let text = "[rune]\ncursor-thickness = 2.5\ncursor-rounded = true\ncursor-smooth = true\n";
    let rune = crate::loader::parse_client(text, std::path::Path::new("config.toml"))?.rune;
    assert_eq!(rune.cursor_thickness, Some(2.5));
    assert_eq!(
        (rune.cursor_rounded, rune.cursor_smooth),
        (Some(true), Some(true))
    );
    Ok(())
}
