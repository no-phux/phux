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
/// One window that is open already. Only a Mac shows such a one.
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

/// Which screen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Of {
    /// `DP-1`, on a Mac `2`, and the first one without.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub of: Option<String>,
}

/// Which window that is open already.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Open {
    /// What its program is called.
    pub program: String,
    /// A part of its title. Without one it is the front window of the program.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

#[cfg(target_os = "macos")]
pub(crate) use said::JPEG;
pub use said::declaration;
pub(crate) use said::{LOOK, OUTPUTS, PNG, SIZE};

mod said {
    use phux_resource::creator::{CONTRACT, Size, SizeUnit};
    use serde_json::{Value, json};

    use super::{APP, CREATOR, ENDS_WITH, ENV, FORMAT, SCREEN, WINDOW};

    const PICTURE: &str = "picture";
    /// The method that answers with a picture of now.
    pub(crate) const LOOK: &str = "look";
    pub(crate) const PNG: &str = "image/png";
    /// What a picture comes as: the name of the output, and its format.
    pub(crate) type Output = (&'static str, &'static str);
    #[cfg(target_os = "linux")]
    pub(crate) const OUTPUTS: &[Output] = &[(PICTURE, PNG)];
    #[cfg(target_os = "macos")]
    pub(crate) const JPEG: &str = "image/jpeg";
    /// On a Mac one that moves well, and one without loss for who can draw nothing
    /// else.
    #[cfg(target_os = "macos")]
    pub(crate) const OUTPUTS: &[Output] = &[(PICTURE, JPEG), ("sharp", PNG)];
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
        (LOOK, true, &[]),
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
    const FLAVORS: [Made; 3] = [
        (APP, "Program with windows", None),
        // It says why there is none.
        (WINDOW, "Window of this computer", Some("window")),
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
        // Whoever may only watch gets the picture and nothing more. What was
        // copied, and a tree, have what no picture shows: a password that was
        // pasted, or text that is scrolled away. And whoever knows the way there
        // can type there.
        let verb = if *name == LOOK { "observe" } else { "input" };
        let mut method = json!({
            "name": name,
            "effect": if *reads { "read" } else { "write" },
            "need": need(verb, class),
            "drives": !reads,
            "args_schema": object(args).to_string(),
            "repeat": if *reads { "safe" } else { "once" },
            "timeout_ms": 30_000,
        });
        if *name == ENDS_WITH {
            method["need"]["verbs"] = json!(["input", "organize"]);
            method["names"] = json!({
                "arg": "block", "need": need("organize", None), "ties": true,
            });
        }
        method
    }

    /// The declaration, as the server reads it.
    ///
    /// A private screen shows what was
    /// started on it, and a program there can do what one in a terminal can. So
    /// it takes the same rights as a terminal. The screen of a person shows what
    /// phux did not start, and takes a right that names it.
    #[must_use]
    pub fn declaration() -> Value {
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
        let open = json!({
            "type": "object",
            "properties": {"program": {"type": "string"}, "title": {"type": "string"}},
            "required": ["program"],
            "additionalProperties": false,
        });
        json!({
            "name": CREATOR,
            "version": env!("CARGO_PKG_VERSION"),
            "contract": CONTRACT,
            "flavors": FLAVORS
                .iter()
                .map(|(name, title, class)| {
                    let options = match *name {
                        APP => &options,
                        SCREEN => &of,
                        _ => &open,
                    };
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
            "outputs": OUTPUTS.iter().map(|(name, format)| json!({
                "name": name, "delivery": "snapshot", "formats": [format],
                "watch": need("observe", class),
            })).collect::<Vec<_>>(),
            "input": [phux_protocol::v2::terminal::EVENT],
            "input_need": need("input", class),
            "size": "pixels",
            "uses_ssh_keys": is_own,
            "methods": methods.collect::<Vec<_>>(),
            "facts": {
                "placeable": true, "needs_binding": false, "can_be_bound_to": is_own,
                // What is found under that name later may be another window, which
                // nobody chose to show.
                "can_run_again": name != WINDOW, "controllable": true, "ends_with": "creator",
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

        /// Watching is seeing the picture. All that says more, or does something,
        /// takes the right to type.
        #[test]
        fn whoever_only_watches_gets_the_picture_and_nothing_more() {
            const RIGHTS: [(&str, &str); 11] = [
                ("look", "observe"),
                ("copy", "input"),
                ("env", "input"),
                ("tree", "input"),
                ("ends_with", "input"),
                ("click", "input"),
                ("drag", "input"),
                ("type", "input"),
                ("paste", "input"),
                ("key", "input"),
                ("scroll", "input"),
            ];
            let said = super::declaration();
            let flavors = said["flavors"].as_array().into_iter().flatten();
            let mut seen = std::collections::BTreeSet::new();
            for flavor in flavors {
                let class = &flavor["open_need"]["class"];
                for output in flavor["outputs"].as_array().into_iter().flatten() {
                    assert_eq!(output["watch"]["verbs"][0], "observe");
                }
                assert_eq!(flavor["input_need"]["verbs"][0], "input");
                for method in flavor["methods"].as_array().into_iter().flatten() {
                    let name = method["name"].as_str().unwrap_or_default();
                    let verb = RIGHTS.iter().find(|(one, _)| *one == name);
                    let verb = verb.map(|(_, verb)| *verb);
                    assert_eq!(method["need"]["verbs"][0].as_str(), verb, "{name}");
                    assert_eq!(&method["need"]["class"], class, "{name}");
                    if name == super::ENDS_WITH {
                        assert_eq!(method["need"]["verbs"][1], "organize");
                        assert_eq!(method["names"]["arg"], "block");
                        assert_eq!(method["names"]["ties"], true);
                        assert_eq!(method["names"]["need"]["verbs"][0], "organize");
                    }
                    seen.insert(name.to_owned());
                }
            }
            // On a Mac nothing has a way in for others.
            #[cfg(target_os = "linux")]
            assert!(seen.contains(super::ENDS_WITH));
            assert!(seen.len() >= RIGHTS.len() - 2, "{seen:?}");
        }
    }
}
