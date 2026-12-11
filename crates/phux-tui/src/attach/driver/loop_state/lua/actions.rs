//! The client actions Lua ops become: key-bound actions by name, and
//! floating panes as `popup` command lines.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use phux_config::keybind::ResolvedAction;
use phux_lua::client::{Direction, Float};

pub(super) fn action(name: &str, args: &[(&str, toml::Value)]) -> ResolvedAction {
    crate::attach::resolved(
        name,
        args.iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect::<BTreeMap<_, _>>(),
    )
}

pub(super) fn text(s: &str) -> toml::Value {
    toml::Value::String(s.to_owned())
}

pub(super) const fn word(direction: Direction) -> &'static str {
    match direction {
        Direction::Left => "left",
        Direction::Right => "right",
        Direction::Up => "up",
        Direction::Down => "down",
    }
}

/// `argv` as one `sh -c` line.
fn shell_line(argv: &[String]) -> String {
    argv.iter()
        .map(|arg| {
            let plain = !arg.is_empty()
                && arg
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_./=:,@%+".contains(&b));
            if plain {
                arg.clone()
            } else {
                format!("'{}'", arg.replace('\'', r"'\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A floating pane as a `popup`: its command, with its environment set and
/// a shell when it names none.
/// `rex_bin`, phux's `rex` for plugin scripts, goes in as `REX_BIN_DIR`
/// unless the float sets its own.
pub(super) fn popup(float: &Float, rex_bin: Option<&std::path::Path>) -> ResolvedAction {
    let mut line = String::new();
    let own = float
        .env
        .iter()
        .any(|(key, _)| key == phux_lua::shim::REX_BIN_DIR);
    let rex = rex_bin.filter(|_| !own).map(|dir| {
        (
            phux_lua::shim::REX_BIN_DIR.to_owned(),
            dir.to_string_lossy().into_owned(),
        )
    });
    for (key, value) in rex.iter().chain(&float.env) {
        let name = !key.is_empty()
            && !key.starts_with(|c: char| c.is_ascii_digit())
            && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if name {
            let _ = write!(line, "{key}={} ", shell_line(std::slice::from_ref(value)));
        }
    }
    if float.command.is_empty() {
        // `sh` expands this; it is not a format string.
        #[allow(clippy::literal_string_with_formatting_args)]
        line.push_str("exec \"${SHELL:-sh}\"");
    } else {
        line.push_str("exec ");
        line.push_str(&shell_line(&float.command));
    }
    let mut args = vec![("command", toml::Value::String(line))];
    if let Some(cwd) = &float.cwd {
        args.push(("cwd", text(cwd)));
    }
    action("popup", &args)
}

pub(super) fn select_window(index: usize) -> ResolvedAction {
    action(
        "select-tab",
        &[(
            "index",
            toml::Value::Integer(i64::try_from(index).unwrap_or(0)),
        )],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_become_popups_with_their_environment() {
        let float = Float {
            command: vec!["fzf".to_owned(), "--prompt".to_owned(), "a b".to_owned()],
            cwd: Some("/tmp".to_owned()),
            env: vec![("X".to_owned(), "1 2".to_owned())],
            label: None,
            bounds: None,
            focus: true,
            initial_input: None,
        };
        let popup = popup(&float, Some(std::path::Path::new("/s/rex-bin")));
        assert_eq!(popup.action, "popup");
        assert_eq!(
            popup.args["command"].as_str(),
            Some("REX_BIN_DIR=/s/rex-bin X='1 2' exec fzf --prompt 'a b'")
        );
        assert_eq!(popup.args["cwd"].as_str(), Some("/tmp"));
    }
}
