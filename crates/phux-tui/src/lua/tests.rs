use std::io::Write as _;

use phux_config::{Action, KeybindingsCfg};

use super::*;

fn loaded(source: &str) -> Loaded {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("init.lua");
    let mut file = std::fs::File::create(&path).expect("create");
    file.write_all(source.as_bytes()).expect("write");
    phux_lua::worker::inspect(&path)
}

fn args_of(action: &Action) -> BTreeMap<String, toml::Value> {
    match action {
        Action::Parameterized(p) => p.args.clone(),
        Action::Bare(name) => panic!("bare {name}"),
    }
}

#[test]
fn lua_keys_join_the_global_table_and_config_wins() {
    let file = loaded(
        r#"
        rex.action{ name = "pick_file", title = "Pick a File", run = function() end }
        rex.bind("alt+cmd+f", "pick_file")
        rex.bind("ctrl+cmd+l", "pick_file", { direction = "right" })
        rex.bind("ctrl+g", function() return true end)
        rex.bind("resize/h", "pick_file")
        rex.bind("ctrl+q", "pick_file")
        "#,
    );
    assert!(file.error.is_none(), "{:?}", file.error);
    let mut kb = KeybindingsCfg::default();
    kb.global
        .insert("C-q".to_owned(), Action::Bare("detach".to_owned()));
    merge_bindings(&mut kb, &file);

    let picked = args_of(&kb.global["M-D-f"]);
    assert_eq!(picked["plugin"].as_str(), Some(PLUGIN));
    assert_eq!(picked["id"].as_str(), Some("pick_file"));
    let directed = args_of(&kb.global["C-D-l"]);
    assert_eq!(
        directed["input"]
            .get("direction")
            .and_then(toml::Value::as_str),
        Some("right")
    );
    let key = args_of(&kb.global["C-g"]);
    assert_eq!(key["id"].as_str(), Some("key:ctrl+g"));
    assert!(kb.modes["resize"].contains_key("h"));
    assert_eq!(kb.global["C-q"], Action::Bare("detach".to_owned()));

    let entries: Vec<_> = entries(file.actions).collect();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].title, "Pick a File");
    assert_eq!(entries[0].plugin_id, PLUGIN);
}

#[test]
fn a_bad_mode_and_conflicting_sequence_leave_newer_and_unrelated_keys_working() {
    let file = loaded(
        r#"
        rex.bind("ctrl+g", "older")
        rex.bind("ctrl+g>h", "newer")
        rex.bind("Bad/h", "invalid")
        rex.bind("Bad/j", "also_invalid")
        rex.bind("ctrl+k", "other")
    "#,
    );
    assert!(file.error.is_none(), "{:?}", file.error);
    assert_eq!(file.diagnostics.len(), 1);
    assert_eq!(file.diagnostics[0].source.as_deref(), Some("init.lua:4"));
    assert!(file.diagnostics[0].message.contains("Bad"));
    let mut kb = KeybindingsCfg::default();
    merge_bindings(&mut kb, &file);
    assert!(!kb.modes.contains_key("Bad"));
    assert!(!kb.global.contains_key("C-g"));
    assert_eq!(args_of(&kb.global["C-g h"])["id"].as_str(), Some("newer"));
    assert!(kb.global.contains_key("C-k"));
    assert!(Resolver::new(&kb).is_ok());
}

#[test]
fn lua_aliases_respect_table_scoped_unbinds() -> Result<(), phux_config::ConfigError> {
    let mut kb = phux_config::parse_with_defaults(
        "[keybindings.prefix-table]\n'C-M-8'='none'\n[keybindings.global]\n'M-C-9'='none'\n[keybindings.modes.pick]\n'M-C-8'='none'",
        Path::new("config.toml"),
    )?.keybindings;
    let file = loaded(
        r#"
        rex.mode("pick")
        rex.bind("ctrl+alt+8", "global")
        rex.bind("ctrl+alt+9", "blocked")
        rex.bind("pick/ctrl+alt+8", "blocked")
        rex.bind("pick/ctrl+alt+9", "local_action")
    "#,
    );
    assert!(file.error.is_none(), "{:?}", file.error);
    merge_bindings(&mut kb, &file);
    assert!(kb.global.contains_key("C-M-8"));
    assert!(!kb.global.contains_key("C-M-9"));
    assert!(!kb.modes["pick"].contains_key("C-M-8"));
    assert!(kb.modes["pick"].contains_key("C-M-9"));
    Ok(())
}

#[test]
fn questions_answer_once_and_cancel_on_drop() {
    let (reply, answers) = std::sync::mpsc::channel();
    let n = ask(reply);
    let commit = answer_action(n, Some("b".to_owned()));
    let id = commit.args["id"].as_str().unwrap_or_default().to_owned();
    assert!(route(PLUGIN, &id, &commit.args, Scope::new(Origin::Key)));
    assert_eq!(answers.try_recv().ok(), Some(Answer::Id("b".to_owned())));
    assert!(!questions().contains_key(&n));

    let (reply, answers) = std::sync::mpsc::channel();
    let n = ask(reply);
    drop(Asking::new(
        Box::new(crate::render::overlay::ToastOverlay::new(
            "x",
            Vec::new(),
            &crate::render::Theme::default(),
        )),
        n,
        std::time::Instant::now(),
    ));
    assert_eq!(answers.try_recv().ok(), Some(Answer::none("cancelled")));
    assert!(!route(
        "other",
        "x",
        &BTreeMap::new(),
        Scope::new(Origin::Key)
    ));
}

#[test]
fn scope_uses_the_host_ids() {
    let s = scope(
        Origin::Key,
        Some("session:abc".to_owned()),
        Some(&phux_protocol::ResourceId::local(7)),
    );
    assert_eq!(s.session_id.as_deref(), Some("session:abc"));
    assert_eq!(s.block_id.as_deref(), Some("block:7"));
    let satellite = phux_protocol::ResourceId::Satellite {
        host: phux_protocol::ids::SatelliteHost::new("box"),
        id: 3,
    };
    let s = scope(Origin::Key, None, Some(&satellite));
    assert_eq!(s.block_id.as_deref(), Some("block:box/@3"));
    assert_eq!(phux_lua::parse_block("block:box/@3").ok(), Some(satellite));
}

/// Rex modes become phux modes, entered and left with phux's own actions;
/// `rex.unbind` drops a default key but not one `config.toml` changed.
#[test]
fn modes_and_unbinds_map_onto_phux_keys() {
    let file = loaded(
        r#"
        rex.mode("repeat", { exclusive = true })
        rex.bind("repeat/escape", "client.mode.exit")
        rex.bind("ctrl+r", "client.mode.enter", { name = "repeat" })
        rex.unbind("resize/h")
        rex.unbind("resize/j")
        "#,
    );
    assert!(file.error.is_none(), "{:?}", file.error);
    let shipped =
        phux_config::parse_str(phux_config::DEFAULT_CONFIG_TOML, Path::new("default.toml"))
            .expect("defaults parse")
            .keybindings;
    let mut kb = KeybindingsCfg::default();
    kb.modes
        .insert("resize".to_owned(), shipped.modes["resize"].clone());
    let mine = Action::Bare("detach".to_owned());
    kb.modes
        .get_mut("resize")
        .expect("resize")
        .insert("j".to_owned(), mine.clone());
    merge_bindings(&mut kb, &file);

    assert!(kb.mode_options["repeat"].exclusive);
    assert_eq!(args_of(&kb.global["C-r"])["name"].as_str(), Some("repeat"));
    assert_eq!(
        kb.modes["repeat"]["Esc"],
        Action::Bare("exit-mode".to_owned())
    );
    assert!(!kb.modes["resize"].contains_key("h"));
    assert_eq!(kb.modes["resize"]["j"], mine);
}
