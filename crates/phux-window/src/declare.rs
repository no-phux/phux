//! What this creator says of itself.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// The name it registers under.
pub const CREATOR: &str = "sh.phux.window";
/// A program on a screen of its own, or such a screen without one.
pub const APP: &str = "app";
/// The screen of whoever sits at this computer.
pub const SCREEN: &str = "screen";
/// A window that a program of this computer shows already. Only a Mac has it: a
/// picture of one from Linux would show what lies over it too.
pub const WINDOW: &str = "window";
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

/// Which window, or which screen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Of {
    /// A window is `PROGRAM`, or `PROGRAM:TITLE` with a part of its title. A screen
    /// is `DP-1`, on a Mac `2`, and the first one without.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub of: Option<String>,
}

pub(crate) use said::{PICTURE, PNG, SIZE, declaration};

mod said {
    use phux_resource::creator::{CONTRACT, Size, SizeUnit};
    use serde_json::{Value, json};

    #[cfg(target_os = "macos")]
    use super::WINDOW;
    use super::{APP, CREATOR, ENDS_WITH, ENV, FORMAT, SCREEN};

    pub(crate) const PICTURE: &str = "picture";
    pub(crate) const PNG: &str = "image/png";
    /// How large it is until somebody looks at it.
    pub(crate) const SIZE: Size = Size {
        width: 1280,
        height: 800,
        unit: SizeUnit::Pixels,
        cell: None,
        scale: None,
    };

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

    /// What is made here: its name, its title, and the class that a right to it has
    /// to name. One without a class shows nothing but what was started in it.
    type Made = (&'static str, &'static str, Option<&'static str>);

    #[cfg(target_os = "linux")]
    const FLAVORS: [Made; 2] = [
        (APP, "Program with windows", None),
        (SCREEN, "Screen of this computer", Some("display")),
    ];
    /// A Mac has no private screens: what runs there is on the person's own.
    #[cfg(target_os = "macos")]
    const FLAVORS: [Made; 3] = [
        (APP, "Program with windows", Some("window")),
        (WINDOW, "Window of this computer", Some("window")),
        (SCREEN, "Screen of this computer", Some("display")),
    ];

    /// Whether such a one has that method.
    fn has(flavor: &str, class: Option<&str>, method: &str) -> bool {
        match method {
            ENV | ENDS_WITH => class.is_none(),
            "tree" => flavor != SCREEN,
            _ => true,
        }
    }

    fn need(verb: &str, class: Option<&str>) -> Value {
        class.map_or_else(
            || json!({"verbs": [verb]}),
            |class| json!({"verbs": [verb], "class": class}),
        )
    }

    fn method((name, reads, args): &Method, class: Option<&str>) -> Value {
        // Whoever knows the way there can type there. And what a person copied
        // need not have been on their screen.
        let is_open = *reads && *name != ENV && !(*name == "copy" && class.is_some());
        json!({
            "name": name,
            "effect": if *reads { "read" } else { "write" },
            "need": need(if is_open { "observe" } else { "input" }, class),
            "drives": !reads,
            "args_schema": object(args).to_string(),
            "repeat": if *reads { "safe" } else { "once" },
            "timeout_ms": 30_000,
        })
    }

    /// The declaration, as the server reads it. Such a screen shows what was
    /// started on it, and a program there can do what one in a terminal can. So
    /// it takes the same rights as a terminal. The screen of a person shows what
    /// phux did not start, and takes a right that names it.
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
        let of = json!({
            "type": "object",
            "properties": {"of": {"type": "string"}},
            "additionalProperties": false,
        });
        json!({
            "name": CREATOR,
            "version": env!("CARGO_PKG_VERSION"),
            "contract": CONTRACT,
            "flavors": FLAVORS
                .iter()
                .map(|(name, title, class)| {
                    let options = if *name == APP { &options } else { &of };
                    flavor(name, title, options, *class)
                })
                .collect::<Vec<_>>(),
        })
    }

    fn flavor(name: &str, title: &str, options: &Value, class: Option<&str>) -> Value {
        // What phux started ends with its server, and may be started again.
        let is_own = class.is_none();
        let methods = METHODS.iter().filter(|(one, ..)| has(name, class, one));
        let methods = methods.map(|one| method(one, class));
        json!({
            "name": name,
            "title": title,
            "open_need": need("create", class),
            "options_schema": options.to_string(),
            "options_format": FORMAT,
            "outputs": [{
                "name": PICTURE, "delivery": "snapshot", "formats": [PNG],
                "watch": need("observe", class),
            }],
            "input": [phux_protocol::v2::terminal::EVENT],
            "input_need": need("input", class),
            "size": "pixels",
            "uses_ssh_keys": is_own,
            "methods": methods.collect::<Vec<_>>(),
            "facts": {
                "placeable": true, "needs_binding": false, "can_be_bound_to": is_own,
                "can_run_again": true, "controllable": true, "ends_with": "creator",
                "holds_server": is_own, "converses": false,
            },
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

        /// It need not have been on their screen.
        #[test]
        fn what_a_person_copied_is_not_for_whoever_only_watches() {
            let said = super::declaration();
            for flavor in said["flavors"].as_array().into_iter().flatten() {
                let methods = flavor["methods"].as_array().into_iter().flatten();
                let copy = methods.filter(|method| method["name"] == "copy");
                let class = &flavor["open_need"]["class"];
                let verb = if class.is_null() { "observe" } else { "input" };
                for copy in copy {
                    assert_eq!(copy["need"]["verbs"][0], verb, "{flavor}");
                    assert_eq!(&copy["need"]["class"], class);
                }
            }
        }
    }
}
