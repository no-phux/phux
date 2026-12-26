//! The file's keys as a layer of `config.toml`, for a client that has key
//! modes and sequences: the Blood terminal client lays it between phux's own
//! keys and the person's, so `config.toml` wins as it does in the Rust client.

use phux_lua::BindingInfo;
use phux_lua::keys::KeySpec;
use phux_lua::worker::Loaded;
use serde_json::Value;
use toml::{Table, Value as Toml};

/// The plugin that Lua's actions run under in a client.
const PLUGIN: &str = "lua";
/// Before a key in the place of an action: what the key does is more than
/// one action without arguments.
const KEY: &str = "key:";

pub(super) fn layer(loaded: &Loaded) -> String {
    let mut keys = Table::new();
    for mode in &loaded.modes {
        let _ = part(part(&mut keys, "modes"), &mode.name);
        part(part(&mut keys, "mode-options"), &mode.name)
            .insert("exclusive".to_owned(), mode.exclusive.into());
    }
    for key in &loaded.unbound {
        table_of(&mut keys, key).insert(key.to_phux(), "none".into());
    }
    // The oldest first, so that the newest binding of a key is the one that counts.
    for bound in &loaded.bindings {
        table_of(&mut keys, &bound.key).insert(bound.key.to_phux(), runs(bound));
    }
    if keys.is_empty() {
        return String::new();
    }
    Table::from_iter([("keybindings".to_owned(), Toml::Table(keys))]).to_string()
}

/// The table `name` in `of`, which is made when it is not there.
fn part<'a>(of: &'a mut Table, name: &str) -> &'a mut Table {
    let entry = of.entry(name).or_insert_with(|| Table::new().into());
    match entry {
        Toml::Table(table) => table,
        _ => unreachable!("only tables are put here"),
    }
}

fn table_of<'a>(keys: &'a mut Table, key: &KeySpec) -> &'a mut Table {
    match &key.mode {
        Some(mode) => part(part(keys, "modes"), mode),
        None => part(keys, "global"),
    }
}

fn action(name: &str, args: &[(&str, &str)]) -> Toml {
    let args = args
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).into()));
    Toml::Table(
        std::iter::once(("action".to_owned(), name.into()))
            .chain(args)
            .collect(),
    )
}

/// The key modes are the client's own; everything else runs in Lua.
fn runs(bound: &BindingInfo) -> Toml {
    let mode = || bound.args.as_ref()?.get("name").and_then(Value::as_str);
    match (bound.action.as_deref(), &bound.args) {
        (Some("client.mode.exit"), _) => return "exit-mode".into(),
        (Some("client.mode.enter"), _) => {
            if let Some(mode) = mode() {
                return action("enter-mode", &[("name", mode)]);
            }
        }
        (Some(name), None) => {
            return action("plugin-action", &[("plugin", PLUGIN), ("id", name)]);
        }
        _ => {}
    }
    let id = format!("{KEY}{}", bound.key);
    action("plugin-action", &[("plugin", PLUGIN), ("id", &id)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layer_has_modes_sequences_and_keys_given_up() {
        let dir = tempfile::tempdir().expect("a folder");
        let file = dir.path().join("init.lua");
        std::fs::write(
            &file,
            r#"
rex.action{ name = "greet", title = "Greet", run = function() end }
rex.bind("ctrl+alt+g", "greet")
rex.bind("ctrl+b>c", function() end)
rex.bind("alt+d", "pane.split", { direction = "down" })
rex.mode("resize", { exclusive = true })
rex.bind("resize/h", "greet")
rex.bind("resize/q", "client.mode.exit")
rex.bind("ctrl+alt+r", "client.mode.enter", { name = "resize" })
rex.unbind("alt+x")
"#,
        )
        .expect("the file");
        let loaded = phux_lua::worker::inspect(&file);
        assert_eq!(loaded.error, None);
        let layer: Table = layer(&loaded).parse().expect("TOML");
        let keys = &layer["keybindings"];
        let lua = |id: &str| action("plugin-action", &[("plugin", "lua"), ("id", id)]);
        assert_eq!(keys["global"]["C-M-g"], lua("greet"));
        assert_eq!(keys["global"]["C-b c"], lua("key:ctrl+b>c"));
        assert_eq!(keys["global"]["M-d"], lua("key:alt+d"));
        assert_eq!(keys["global"]["M-x"].as_str(), Some("none"));
        assert_eq!(keys["modes"]["resize"]["h"], lua("greet"));
        assert_eq!(keys["modes"]["resize"]["q"].as_str(), Some("exit-mode"));
        assert_eq!(
            keys["global"]["C-M-r"],
            action("enter-mode", &[("name", "resize")])
        );
        assert_eq!(
            keys["mode-options"]["resize"]["exclusive"].as_bool(),
            Some(true)
        );
    }
}
