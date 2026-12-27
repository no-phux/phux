//! The keys of `config.toml` that do nothing with a phux 2.0 server and its
//! terminal UI, and what does the same there.
//!
//! They still load, since a 1.x server and the older apps read the same file.
//! A key that only an app reads is not in the list: that app still does what
//! the key says.
//!
//! This is the only list of them. `phux config check`, `phux config set`, the
//! start of a server and the config reference take it from here.

use crate::{ConfigError, ConfigProvenance, LayerSource};

/// A key that is set for nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unused {
    /// As a person looks for it: a key, a whole table, or `table[].key` for a
    /// key of each entry in an array.
    pub key: &'static str,
    /// What is so instead, and what to do.
    pub instead: &'static str,
    /// What 2.0 does whatever is set. Who wants just that misses nothing.
    does: Option<&'static str>,
}

const fn row(key: &'static str, instead: &'static str) -> Unused {
    Unused {
        key,
        instead,
        does: None,
    }
}

const fn does(key: &'static str, does: &'static str, instead: &'static str) -> Unused {
    Unused {
        key,
        instead,
        does: Some(does),
    }
}

const KEPT: &str = "`phux spawn --retain` keeps a pane after its program ended";
const COLOR: &str = "the terminal UI draws no colour for it";
const HOST_COLOR: &str =
    "the terminal UI draws no colour for it; `phux host ls --json` still names it";
const HOSTS: &str = "the sidebar asks no command for other computers";
const JUDGE: &str = "nothing there sorts panes into sessions; `phux mv` moves one";

/// Every such key, in the order of the reference.
pub const UNUSED: &[Unused] = &[
    does(
        "defaults.cwd-inheritance",
        "inherit-focused",
        "a new pane begins in the folder of the one in front; `phux spawn --cwd` and `phux new --cwd` name another",
    ),
    row(
        "defaults.fixed-cwd",
        "`phux spawn --cwd` and `phux new --cwd` name a folder",
    ),
    row(
        "defaults.window-size",
        "whoever types in a pane sizes it; `defaults.lock-size` and `phux attach --lock-size` keep yours",
    ),
    does("defaults.retain-on-exit", "false", KEPT),
    row("defaults.retain-on-exit-secs", KEPT),
    row("defaults.retain-on-exit-max-secs", KEPT),
    row("defaults.retain-on-exit-max", KEPT),
    row(
        "defaults.event-journal-entries",
        "the server has its own limit",
    ),
    row(
        "defaults.event-journal-bytes",
        "the server has its own limit",
    ),
    row(
        "limits.metadata-value-bytes",
        "the server has its own limit",
    ),
    row("sidebar.hosts", HOSTS),
    row("sidebar.hosts-provider", HOSTS),
    row("sidebar.hosts-refresh-secs", HOSTS),
    row("sidebar.view", "the sidebar has one view"),
    row("sidebar.views", "the sidebar has one view"),
    row("sessions", COLOR),
    row("host.color", HOST_COLOR),
    row("remote[].color", HOST_COLOR),
    row("satellites[].color", HOST_COLOR),
    row(
        "projects",
        "`phux project` is not in phux 2.0 yet; `phux new --cwd` begins a session in a folder",
    ),
    row("organize", JUDGE),
    row(
        "share",
        "`phux share create` shares a folder, and `phux config check` prints that line for each one here",
    ),
    row("voice", "nothing there turns speech into text"),
    row(
        "mirrors",
        "nothing there mirrors a display or a window; keep it until your 1.x sessions have come over",
    ),
    row(
        "producers",
        "none is started, and `phux spawn -- COMMAND` runs one but does not start it again; keep it until your 1.x sessions have come over",
    ),
    row("labs.block-model", "2.0 is what it tried out"),
    row("labs.resync-logs", "the 2.0 server logs no such thing"),
];

impl Unused {
    /// What a person is told of it.
    #[must_use]
    pub fn message(&self) -> String {
        format!("does nothing with a phux 2.0 server: {}", self.instead)
    }

    /// Whether 2.0 does what this value asks for all the same.
    fn does(&self, value: &toml::Value) -> bool {
        self.does.is_some_and(|does| is(value, does))
    }

    /// Who set it, if someone did and it makes a difference.
    fn set_by<'a>(
        &self,
        merged: &toml::Table,
        provenance: &'a ConfigProvenance,
    ) -> Option<&'a LayerSource> {
        let (path, entry_key) = match self.key.split_once("[].") {
            Some((array, key)) => (array, Some(key)),
            None => (self.key, None),
        };
        let value = value_at(merged, path)?;
        if let Some(key) = entry_key {
            let mut entries = value.as_array()?.iter();
            entries.find(|entry| entry.get(key).is_some())?;
        }
        if self.does(value) {
            return None;
        }
        let mut origins = provenance.keys.iter().filter(|(key, _)| {
            let rest = key.strip_prefix(path);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        });
        origins.find_map(|(_, origin)| {
            let layer = provenance.layers.get(origin.layer)?;
            (*layer != LayerSource::Defaults).then_some(layer)
        })
    }
}

fn value_at<'a>(table: &'a toml::Table, path: &str) -> Option<&'a toml::Value> {
    let mut parts = path.split('.');
    let first = table.get(parts.next()?)?;
    parts.try_fold(first, |value, part| value.get(part))
}

fn is(value: &toml::Value, word: &str) -> bool {
    value.as_str().map_or_else(
        || value.as_bool().is_some_and(|on| on.to_string() == word),
        |text| text == word,
    )
}

/// The one for a key that `phux config set` takes, unless 2.0 does what this
/// value asks for all the same.
pub(crate) fn of(key: &str, value: &toml::Value) -> Option<&'static Unused> {
    let mut held = UNUSED.iter().filter(|unused| {
        let rest = key.strip_prefix(unused.key);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    });
    held.find(|unused| !unused.does(value))
}

/// Those that are set in these files, and by which.
pub(crate) fn set_in<'a>(
    merged: &'a toml::Table,
    provenance: &'a ConfigProvenance,
) -> impl Iterator<Item = (&'static Unused, &'a LayerSource)> {
    let with = |unused: &'static Unused| Some((unused, unused.set_by(merged, provenance)?));
    UNUSED.iter().filter_map(with)
}

/// Those that the person set, for a 2.0 server that starts; none is empty.
///
/// # Errors
///
/// The files can't be read or are no TOML.
pub fn set_now() -> Result<Vec<&'static str>, ConfigError> {
    let path = crate::loader::config_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(Vec::new());
    };
    let (merged, provenance) = crate::merged_config_with_provenance(&text, &path)?;
    Ok(set_in(&merged, &provenance)
        .map(|(unused, _)| unused.key)
        .collect())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::Config;
    use crate::check::check;

    fn told(text: &str) -> Result<Vec<String>, ConfigError> {
        let report = check(text, Path::new("/nonexistent/config.toml"))?;
        assert!(report.is_ok(), "{text}: {report:?}");
        Ok(report.findings.into_iter().map(|one| one.path).collect())
    }

    #[test]
    fn a_key_that_is_set_for_nothing_is_named_once_and_breaks_nothing() -> Result<(), ConfigError> {
        for (text, key) in [
            (
                "[defaults]\nwindow-size = \"smallest\"",
                "defaults.window-size",
            ),
            (
                "[defaults]\ncwd-inheritance = \"home\"",
                "defaults.cwd-inheritance",
            ),
            (
                "[defaults]\nretain-on-exit = true",
                "defaults.retain-on-exit",
            ),
            ("[sidebar]\nhosts = false\nwidth = 30", "sidebar.hosts"),
            ("[organize]\njev = true\noffline = true", "organize"),
            ("[voice]\ntranscriber = [\"hear\"]", "voice"),
            (
                "[[sessions]]\nname = \"api\"\ncolor = \"coral\"",
                "sessions",
            ),
            (
                "[[remote]]\nname = \"a\"\nendpoint = \"quic://a:1\"\n\
                 [[remote]]\nname = \"b\"\nendpoint = \"quic://b:1\"\ncolor = \"navy\"",
                "remote[].color",
            ),
        ] {
            assert_eq!(told(text)?, [key], "{text}");
        }
        Ok(())
    }

    #[test]
    fn each_shared_folder_of_1x_says_how_to_share_it_again() -> Result<(), ConfigError> {
        let text = "[share]\nexcludes = [\".git\", \"my drafts\"]\n\
                    [[share.entries]]\nname = \"notes\"\npath = \"~/it's here\"\n\
                    [[share.entries]]\nname = \"plans\"\npath = \"/data/plans\"";
        let report = check(text, Path::new("/nonexistent/config.toml"))?;
        assert!(report.is_ok(), "{report:?}");
        let said: Vec<_> = report.findings.iter().map(|one| &*one.message).collect();
        for command in [
            r"phux share create ~/'it'\''s here' --name notes --leave-out 'my drafts'",
            "phux share create /data/plans --name plans --leave-out 'my drafts'",
        ] {
            assert!(said.iter().any(|one| one.ends_with(command)), "{said:?}");
        }
        let off = format!(
            "[share]\nenabled = false\n{}",
            &text[text.find("excl").unwrap_or(0)..]
        );
        assert_eq!(told(&off)?, ["share"]);
        Ok(())
    }

    #[test]
    fn nothing_is_said_of_what_nobody_set_or_of_what_2_0_does_anyway() -> Result<(), ConfigError> {
        for text in [
            "",
            "[defaults]\nhistory-limit = 10\ncwd-inheritance = \"inherit-focused\"\nretain-on-exit = false",
            "[[remote]]\nname = \"a\"\nendpoint = \"quic://a:1\"",
        ] {
            assert_eq!(told(text)?, Vec::<String>::new(), "{text}");
        }
        Ok(())
    }

    #[test]
    fn every_key_in_the_list_is_one_that_loads() -> Result<(), serde_json::Error> {
        let schema = serde_json::to_value(schemars::schema_for!(Config))?;
        for unused in UNUSED {
            let mut at = &schema;
            for part in unused.key.split('.') {
                let part = part.trim_end_matches("[]");
                // What the lab ids are is in no schema.
                if part == "block-model" || part == "resync-logs" {
                    assert!(crate::labs::lab(part).is_some(), "{part}");
                    break;
                }
                at = &fields(&schema, at)[part];
                assert!(!at.is_null(), "{}: no {part}", unused.key);
            }
        }
        Ok(())
    }

    /// The fields of what a schema says of a value, or of each in an array.
    fn fields<'a>(
        whole: &'a serde_json::Value,
        at: &'a serde_json::Value,
    ) -> &'a serde_json::Value {
        let points = [&at["$ref"], &at["items"]["$ref"], &at["allOf"][0]["$ref"]];
        let name = points.iter().find_map(|to| to.as_str()?.rsplit('/').next());
        name.map_or(
            &at["properties"],
            |name| &whole["$defs"][name]["properties"],
        )
    }

    #[test]
    fn a_setting_is_found_by_itself_and_by_its_table() {
        let of = |key| super::of(key, &toml::Value::Integer(3)).map(|one| one.key);
        assert_eq!(of("voice.timeout-secs"), Some("voice"));
        assert_eq!(of("defaults.term"), None);
        assert_eq!(of("defaults.shell"), None);
        assert_eq!(of("sidebar.hosts-provider"), Some("sidebar.hosts-provider"));
    }
}
