use std::fmt::Write as _;
use std::path::Path;

use crate::plugin::{PluginLuaGrant, PluginManifestError, load_plugin_manifest};

const HEADER: &str =
    "id = \"acme.bell\"\nname = \"Bell\"\nversion = \"0.1.0\"\nmin_phux_version = \"0.0.2\"\n";

fn plugin(files: &[&str], body: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a temp dir");
    for file in files {
        let path = dir.path().join(file);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("dirs");
        std::fs::write(&path, "rex.on('terminal.bell', function() end)\n").expect("a script");
    }
    std::fs::write(
        dir.path().join("phux-plugin.toml"),
        format!("{HEADER}{body}"),
    )
    .expect("a manifest");
    dir
}

fn load(dir: &Path) -> Result<crate::plugin::PluginManifest, PluginManifestError> {
    load_plugin_manifest(&dir.join("phux-plugin.toml"))
}

fn error(dir: &Path) -> String {
    load(dir).expect_err("the manifest is refused").to_string()
}

#[test]
fn a_script_becomes_a_startup_sidecar_running_phux_lua_script() {
    let dir = plugin(
        &["lua/notify.lua"],
        "[lua.capabilities]\nexec = [\"say\"]\nnetwork = true\n\n\
         [[lua.scripts]]\nname = \"notify\"\npath = \"lua/notify.lua\"\n",
    );
    let manifest = load(dir.path()).expect("the manifest loads");
    let [entry] = manifest.startup.as_slice() else {
        panic!("one startup entry: {:?}", manifest.startup);
    };
    assert_eq!(entry.id, "notify");
    let lua = entry.lua.as_ref().expect("marked as a Lua script");
    assert_eq!(lua.path, manifest.plugin_root.join("lua/notify.lua"));
    assert_eq!(
        lua.capabilities.exec,
        PluginLuaGrant::Only(vec!["say".into()])
    );
    assert_eq!(lua.capabilities.read, PluginLuaGrant::Every(false));
    assert!(lua.capabilities.network);
    assert_eq!(
        entry.command[..4],
        [
            "phux".to_owned(),
            "lua".into(),
            "script".into(),
            lua.path.to_string_lossy().into_owned(),
        ]
    );
    assert_eq!(entry.command[4], "--capabilities");
    let granted: serde_json::Value = serde_json::from_str(&entry.command[5]).expect("JSON");
    assert_eq!(
        granted,
        serde_json::json!({"exec": ["say"], "read": false, "write": false, "network": true})
    );
}

#[test]
fn scripts_follow_startup_entries_and_share_their_ids_and_cap() {
    let dir = plugin(
        &["a.lua"],
        "[[startup]]\nid = \"web\"\ncommand = [\"sleep\", \"30\"]\n\n\
         [[lua.scripts]]\nname = \"watch\"\npath = \"a.lua\"\n",
    );
    let manifest = load(dir.path()).expect("the manifest loads");
    let ids: Vec<_> = manifest.startup.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["web", "watch"]);
    assert!(manifest.startup[0].lua.is_none());

    let clash = plugin(
        &["a.lua"],
        "[[startup]]\nid = \"web\"\ncommand = [\"sleep\", \"30\"]\n\n\
         [[lua.scripts]]\nname = \"web\"\npath = \"a.lua\"\n",
    );
    assert!(error(clash.path()).contains("duplicate plugin startup id 'web'"));

    let mut many = String::new();
    for n in 0..9 {
        let _ = write!(many, "[[lua.scripts]]\nname = \"s{n}\"\npath = \"a.lua\"\n");
    }
    let over = plugin(&["a.lua"], &many);
    assert!(
        error(over.path()).contains("9 [[startup]] and [[lua.scripts]] entries"),
        "{}",
        error(over.path())
    );
}

#[test]
fn a_script_path_must_be_a_lua_file_inside_the_plugin() {
    for (path, why) in [
        (
            "../escape.lua",
            "must be a relative path under the plugin root",
        ),
        (
            "/etc/passwd.lua",
            "must be a relative path under the plugin root",
        ),
        ("notes.txt", "must be a .lua file"),
        ("missing.lua", "does not exist"),
    ] {
        let dir = plugin(
            &["notes.txt"],
            &format!("[[lua.scripts]]\nname = \"s\"\npath = \"{path}\"\n"),
        );
        let message = error(dir.path());
        assert!(
            message.contains("plugin [[lua.scripts]] path") && message.contains(why),
            "{path}: {message}"
        );
    }
}

#[test]
fn script_names_are_path_safe_and_unknown_keys_are_refused() {
    for name in ["server", "..", "a/b", ""] {
        let dir = plugin(
            &["a.lua"],
            &format!("[[lua.scripts]]\nname = \"{name}\"\npath = \"a.lua\"\n"),
        );
        assert!(
            error(dir.path()).contains("invalid plugin lua script name"),
            "{name}"
        );
    }
    let typo = plugin(
        &["a.lua"],
        "[lua.capabilities]\nexecute = true\n[[lua.scripts]]\nname = \"a\"\npath = \"a.lua\"\n",
    );
    assert!(error(typo.path()).contains("execute"));
}

#[test]
fn platforms_carry_over_to_the_sidecar() {
    let dir = plugin(
        &["a.lua"],
        "[[lua.scripts]]\nname = \"a\"\npath = \"a.lua\"\nplatforms = [\"linux\"]\n",
    );
    let manifest = load(dir.path()).expect("the manifest loads");
    assert_eq!(
        manifest.startup[0].platforms,
        Some(vec![crate::plugin::PluginPlatform::Linux])
    );
}
