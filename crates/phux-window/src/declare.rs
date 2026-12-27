//! What this creator says of itself.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// The name it registers under.
pub const CREATOR: &str = "sh.phux.window";
/// A program on a screen of its own, or such a screen without one.
pub const APP: &str = "app";
/// The method that says what a program needs in its environment to be on a screen.
pub const ENV: &str = "env";
/// The method that has a screen live and die with another block.
pub const ENDS_WITH: &str = "ends_with";
/// How options, the arguments of methods and most answers are written.
pub const FORMAT: &str = "application/json";

/// How one is opened.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    /// The program and its arguments. Without one the screen is empty, for what
    /// others start on it.
    pub argv: Vec<String>,
    /// Where it runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<PathBuf>,
    /// What it finds in its environment beside what phux gives it.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}

#[cfg(target_os = "linux")]
pub(crate) use linux::{PICTURE, PNG, declaration};

#[cfg(target_os = "linux")]
mod linux {
    use phux_resource::creator::CONTRACT;
    use serde_json::{Value, json};

    use super::{APP, CREATOR, ENDS_WITH, ENV, FORMAT};

    pub(crate) const PICTURE: &str = "picture";
    pub(crate) const PNG: &str = "image/png";

    /// A method: its name, whether it only reads, and its arguments, those with
    /// a `?` at will.
    type Method = (&'static str, bool, &'static [(&'static str, &'static str)]);

    const METHODS: [Method; 11] = [
        ("look", true, &[]),
        ("copy", true, &[]),
        (ENV, true, &[]),
        ("tree", true, &[]),
        (ENDS_WITH, false, &[("block", "string")]),
        (
            "click",
            false,
            &[("x?", "number"), ("y?", "number"), ("node?", "string")],
        ),
        (
            "drag",
            false,
            &[
                ("x1", "number"),
                ("y1", "number"),
                ("x2", "number"),
                ("y2", "number"),
            ],
        ),
        ("type", false, &[("text", "string")]),
        ("paste", false, &[("text", "string")]),
        ("key", false, &[("key", "string")]),
        (
            "scroll",
            false,
            &[
                ("dx", "number"),
                ("dy", "number"),
                ("x?", "number"),
                ("y?", "number"),
            ],
        ),
    ];

    fn object(fields: &[(&str, &str)]) -> Value {
        let named = |name: &str| name.trim_end_matches('?').to_owned();
        let all = fields
            .iter()
            .map(|(name, kind)| (named(name), json!({"type": kind})));
        let must = fields.iter().filter(|(name, _)| !name.ends_with('?'));
        json!({
            "type": "object",
            "properties": all.collect::<serde_json::Map<_, _>>(),
            "required": must.map(|(name, _)| *name).collect::<Vec<_>>(),
            "additionalProperties": false,
        })
    }

    fn method((name, reads, args): &Method) -> Value {
        // Whoever knows the way there can type there.
        let is_open = *reads && *name != ENV;
        json!({
            "name": name,
            "effect": if *reads { "read" } else { "write" },
            "need": {"verbs": [if is_open { "observe" } else { "input" }]},
            "drives": !reads,
            "args_schema": object(args).to_string(),
            "repeat": if *reads { "safe" } else { "once" },
            "timeout_ms": 30_000,
        })
    }

    /// The declaration, as the server reads it. Such a screen shows what was
    /// started on it, and a program there can do what one in a terminal can. So
    /// it takes the same rights as a terminal.
    pub(crate) fn declaration() -> Value {
        let options = json!({
            "type": "object",
            "properties": {
                "argv": {"type": "array", "items": {"type": "string"}},
                "cwd": {"type": "string"},
                "env": {"type": "object", "additionalProperties": {"type": "string"}},
            },
            "additionalProperties": false,
        });
        json!({
            "name": CREATOR,
            "version": env!("CARGO_PKG_VERSION"),
            "contract": CONTRACT,
            "flavors": [{
                "name": APP,
                "title": "Program with windows",
                "open_need": {"verbs": ["create"]},
                "options_schema": options.to_string(),
                "options_format": FORMAT,
                "outputs": [{
                    "name": PICTURE, "delivery": "snapshot", "formats": [PNG],
                    "watch": {"verbs": ["observe"]},
                }],
                "input": [phux_protocol::v2::terminal::EVENT],
                "input_need": {"verbs": ["input"]},
                "size": "pixels",
                "uses_ssh_keys": true,
                "methods": METHODS.iter().map(method).collect::<Vec<_>>(),
                "facts": {
                    "placeable": true, "needs_binding": false, "can_be_bound_to": true,
                    "can_run_again": true, "controllable": true, "ends_with": "creator",
                    "holds_server": true, "converses": false,
                },
            }],
        })
    }

    #[cfg(test)]
    mod tests {
        use phux_resource::creator::Declaration;

        #[test]
        fn the_server_would_take_it() -> Result<(), Box<dyn std::error::Error>> {
            let said = super::declaration();
            let read = Declaration::read(&said).map_err(|faults| format!("{faults:?}"))?;
            assert_eq!(read.declaration.faults(), []);
            Ok(())
        }
    }
}
