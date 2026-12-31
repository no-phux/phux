use super::*;

const TOKYO_NIGHT: &str = r##"
mode = "dark"

accent = "#7aa2f7"
selection = "#292e42"
muted = "#414868"

background = "#1a1b26"
dark_background = "#13141c"
lighter_background = "#24283b"

foreground = "#a9b1d6"
dark_foreground = "#565f89"
bright_foreground = "#c0caf5"

red = "#f7768e"
yellow = "#e0af68"
green = "#9ece6a"
cyan = "#449dab"
blue = "#7aa2f7"
magenta = "#ad8ee6"

bright_red = "#ff7a93"
bright_blue = "#7da6ff"
"##;

fn rgb(hex: &str) -> Rgb {
    Rgb::parse_hex(hex).expect("test hex")
}

#[test]
fn a_semantic_theme_resolves_and_derives_what_it_omits() {
    let theme = parse(TOKYO_NIGHT, false).expect("loads");
    assert_eq!(theme.mode, ThemeMode::Dark);
    assert_eq!(theme.background(), rgb("#1a1b26"));
    assert_eq!(theme.accent(), rgb("#7aa2f7"));
    assert_eq!(theme.cursor(), rgb("#c0caf5"));
    // Omitted bright colours blend 20% towards white, like Omarchy.
    assert_eq!(theme.get("bright_green"), Some(rgb("#b1d888")));
    // Stated ones are kept verbatim.
    assert_eq!(theme.get("bright_red"), Some(rgb("#ff7a93")));
    assert_eq!(theme.get("orange"), Some(rgb("#e0af68")));
    assert_eq!(theme.get("darker_background"), Some(rgb("#0d0e13")));
    let ansi = theme.ansi16();
    assert_eq!(ansi[0], theme.background());
    assert_eq!(ansi[7], theme.foreground());
    assert_eq!(ansi[8], rgb("#414868"));
    assert_eq!(ansi[15], rgb("#c0caf5"));
}

#[test]
fn a_legacy_color_n_theme_still_resolves() {
    let legacy = r##"
color0 = "#000000"
color7 = "#cccccc"
color1 = "#ff0000"
color2 = "#00ff00"
color3 = "#ffff00"
color4 = "#0000ff"
color5 = "#ff00ff"
color6 = "#00ffff"
color8 = "#555555"
color15 = "#ffffff"
"##;
    let theme = parse(legacy, false).expect("loads");
    assert_eq!(theme.background(), rgb("#000000"));
    assert_eq!(theme.foreground(), rgb("#cccccc"));
    assert_eq!(theme.get("muted"), Some(rgb("#555555")));
    assert_eq!(theme.selection(), rgb("#555555"));
    assert_eq!(theme.accent(), rgb("#0000ff"));
    assert_eq!(theme.mode, ThemeMode::Dark);
}

#[test]
fn mode_falls_back_to_the_marker_then_luminance() {
    let no_mode = "background = \"#ffffff\"\nforeground = \"#000000\"\nred = \"#f00000\"\n\
                   green = \"#00f000\"\nyellow = \"#f0f000\"\nblue = \"#0000f0\"\n\
                   magenta = \"#f000f0\"\ncyan = \"#00f0f0\"\n";
    assert_eq!(parse(no_mode, false).expect("loads").mode, ThemeMode::Light);
    let dark_bg = no_mode.replace("#ffffff", "#101010");
    assert_eq!(parse(&dark_bg, false).expect("loads").mode, ThemeMode::Dark);
    assert_eq!(parse(&dark_bg, true).expect("loads").mode, ThemeMode::Light);
    let said = format!("mode = \"dark\"\n{no_mode}");
    assert_eq!(parse(&said, true).expect("loads").mode, ThemeMode::Dark);
}

#[test]
fn a_theme_missing_a_base_colour_is_refused() {
    let err = parse(
        "background = \"#000000\"\nforeground = \"#ffffff\"\n",
        false,
    );
    assert!(matches!(err, Err(ParseError::Missing("red"))));
    assert!(matches!(parse("not toml", false), Err(ParseError::Toml(_))));
}

#[test]
fn non_hex_values_are_ignored_not_fatal() {
    let text = format!("{TOKYO_NIGHT}\nborder = \"rgb(1,2,3) 45deg\"\n");
    let theme = parse(&text, false).expect("loads");
    assert_eq!(theme.get("border"), None);
}

#[test]
fn names_derive_from_urls_the_way_omarchy_does() {
    for (url, want) in [
        (
            "https://github.com/x/omarchy-tokyo-night-theme.git",
            Some("tokyo-night"),
        ),
        (
            "git@github.com:x/Omarchy-Rose-Pine-Theme",
            Some("rose-pine"),
        ),
        ("https://example.com/phux-nord-theme/", Some("nord")),
        ("https://example.com/plain", Some("plain")),
        ("git@host:solo.git", Some("solo")),
        ("https://example.com/..", None),
        ("https://example.com/-flag", None),
        ("https://example.com/a';'id", None),
    ] {
        assert_eq!(name_from_url(url).as_deref(), want, "{url}");
    }
}

#[test]
fn reserved_keys_select_and_the_rest_override() {
    let mut cfg = ThemeCfg::default();
    assert_eq!(cfg.selection(), ThemeSelection::None);
    cfg.slots.insert("name".into(), "nord".into());
    cfg.slots.insert("accent".into(), "#123456".into());
    assert_eq!(cfg.selection(), ThemeSelection::Name("nord"));
    cfg.slots.insert("file".into(), "/x/colors.toml".into());
    assert_eq!(cfg.selection(), ThemeSelection::File("/x/colors.toml"));
    let overrides: Vec<_> = cfg.slot_overrides().map(|(k, _)| k.as_str()).collect();
    assert_eq!(overrides, ["accent"]);
}

#[test]
fn contrast_ratio_matches_wcag_endpoints() {
    assert!((WHITE.contrast_ratio(BLACK) - 21.0).abs() < 0.01);
    assert!((WHITE.contrast_ratio(WHITE) - 1.0).abs() < 1e-9);
    assert_eq!(rgb("#7aa2f7").hex(), "#7aa2f7");
    assert_eq!(Rgb::parse_hex("#7aa2f7ff"), Some(rgb("#7aa2f7")));
    assert_eq!(Rgb::parse_hex("#fff"), None);
}

/// The desktop app's own themes are names here too, in the colours it draws.
#[test]
fn the_desktop_apps_themes_are_in_the_catalog_and_load() {
    let entries = catalog(&[]);
    for shared in phux_design::catalog().shipped("rune") {
        let entry = entries.iter().find(|entry| entry.name == shared.id);
        let colors = entry.map(ThemeEntry::load);
        let Some(Ok(colors)) = colors else {
            panic!("{}: {colors:?}", shared.id);
        };
        assert_eq!(
            colors.background().hex(),
            shared.bg.to_string().to_lowercase()
        );
        assert_eq!(colors.mode == ThemeMode::Dark, shared.dark, "{}", shared.id);
    }
    let colors = resolve_selected(
        &ThemeCfg {
            slots: BTreeMap::from([(NAME_KEY.to_owned(), "dracula".to_owned())]),
        },
        &[],
    );
    let Ok(Some(dracula)) = colors else {
        panic!("{colors:?}");
    };
    assert_eq!(dracula.accent(), rgb("#bd93f9"));
    assert_eq!(dracula.cursor(), rgb("#f8f8f2"));
    // Its black is not its background, and its selection is the design's.
    assert_eq!(dracula.ansi16()[0], rgb("#21222c"));
    assert_eq!(dracula.selection(), rgb("#5c4f7a"));
}
