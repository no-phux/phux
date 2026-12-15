//! `phux config keys`: the key bindings in effect and the layer that set each.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_config::keybind::{BindingDiagnostic, Resolver, binding_layer};
use phux_config::loader as config_loader;
use phux_config::plugin::actions as plugin_actions;
use phux_config::{Action, ConfigProvenance, KeybindingsCfg, LayerSource};

/// One effective binding, as printed.
struct Row {
    /// The table below `[keybindings]`: `global`, `prefix-table`, or
    /// `modes.<name>`.
    table: String,
    keys: String,
    action: String,
    args: BTreeMap<String, toml::Value>,
    /// The layer or plugin that set it, as `--json` reports it.
    source: String,
    /// The line of the source file that sets it, when a config file did.
    line: Option<usize>,
}

impl Row {
    /// The human SOURCE cell: `config.toml:12`, or the bare source when
    /// no file line set it.
    fn location(&self) -> String {
        self.line.map_or_else(
            || self.source.clone(),
            |line| format!("{}:{line}", self.source),
        )
    }
}

/// Each config file a binding came from, parsed once, to find the line
/// that sets the binding. The user's own file is the text already read.
struct LayerFiles<'a> {
    user_path: &'a Path,
    user_input: &'a str,
    parsed: HashMap<PathBuf, Option<toml_edit::Document<String>>>,
}

impl<'a> LayerFiles<'a> {
    fn new(user_path: &'a Path, user_input: &'a str) -> Self {
        Self {
            user_path,
            user_input,
            parsed: HashMap::new(),
        }
    }

    /// The 1-based line of `path` that sets `binding` in `table_path`.
    fn line_of(&mut self, path: &Path, table_path: &str, binding: &str) -> Option<usize> {
        let (user_path, user_input) = (self.user_path, self.user_input);
        let doc = self
            .parsed
            .entry(path.to_path_buf())
            .or_insert_with(|| {
                let text = if path == user_path {
                    Some(user_input.to_owned())
                } else {
                    std::fs::read_to_string(path).ok()
                };
                text.and_then(|text| toml_edit::Document::parse(text).ok())
            })
            .as_ref()?;
        binding_line(doc, table_path, binding)
    }
}

/// The line of `doc` whose key sets `binding` under the dotted
/// `table_path` (`keybindings.modes.resize`), however the file spells the
/// tables (headers, dotted keys or inline tables).
fn binding_line(
    doc: &toml_edit::Document<String>,
    table_path: &str,
    binding: &str,
) -> Option<usize> {
    let mut table: &dyn toml_edit::TableLike = doc.as_table();
    for segment in table_path.split('.') {
        table = table.get(segment)?.as_table_like()?;
    }
    let (key, _) = table.get_key_value(binding)?;
    let start = key.span()?.start;
    Some(doc.raw().get(..start)?.matches('\n').count() + 1)
}

/// `phux config keys [ACTION] [--json]`.
pub(super) fn run_config_keys(filter: Option<&str>, json: bool) -> ExitCode {
    let path = config_loader::config_path();
    let user_input = match std::fs::read_to_string(&path) {
        Ok(body) => body,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => {
            error!("could not read {}: {err}", path.display());
            return ExitCode::FAILURE;
        }
    };
    let (cfg, provenance) = match phux_config::parse_with_provenance(&user_input, &path) {
        Ok(loaded) => loaded,
        Err(err) => {
            error!("{err}");
            return ExitCode::FAILURE;
        }
    };

    // Plugin keys merge exactly as the terminal UI merges them.
    let manifests = phux_config::plugin::load_enabled_manifests(&path, &cfg.plugins);
    let mut keybindings = cfg.keybindings;
    plugin_actions::merge_plugin_bindings(
        &mut keybindings,
        &plugin_actions::entries_from_manifests(&manifests),
    );
    let mut files = LayerFiles::new(&path, &user_input);
    let prefix = keybindings.prefix.clone();
    let (_, skipped) = Resolver::new_effective(&mut keybindings);
    let (prefix_source, prefix_line) = if keybindings.prefix == prefix {
        binding_source(&provenance, "keybindings", "prefix", None, &mut files)
    } else {
        ("defaults".to_owned(), None)
    };
    // `new-window` finds the bindings of `new-tab`, the name it stands for.
    let filter = filter.map(phux_config::vocab::canonical_action);
    let rows = bound_to(rows(&keybindings, &provenance, &mut files), filter);
    if json {
        return print_json(&keybindings.prefix, &prefix_source, &rows, &skipped);
    }
    let prefix_location = prefix_line.map_or_else(
        || prefix_source.clone(),
        |line| format!("{prefix_source}:{line}"),
    );
    print_human(&keybindings.prefix, &prefix_location, &rows, filter);
    for diagnostic in &skipped {
        warn!("skipped {diagnostic}");
    }
    ExitCode::SUCCESS
}

/// Global bindings first, then the prefix table, then each key mode, each
/// in key order. A mode's keys read `mode:<name> <key>`.
fn rows(
    keybindings: &KeybindingsCfg,
    provenance: &ConfigProvenance,
    files: &mut LayerFiles<'_>,
) -> Vec<Row> {
    let mut tables = vec![
        ("global".to_owned(), &keybindings.global, None),
        (
            "prefix-table".to_owned(),
            &keybindings.prefix_table,
            Some(keybindings.prefix.clone()),
        ),
    ];
    tables.extend(keybindings.modes.iter().map(|(mode, bindings)| {
        (
            format!("modes.{mode}"),
            bindings,
            Some(format!("mode:{mode}")),
        )
    }));
    let mut rows = Vec::new();
    for (table, bindings, lead) in tables {
        let table_path = format!("keybindings.{table}");
        for (binding, action) in bindings {
            let (action, args) = match action {
                Action::Bare(name) => (name.clone(), BTreeMap::new()),
                Action::Parameterized(p) => (p.action.clone(), p.args.clone()),
            };
            // A plugin-contributed key has no layer; name its plugin.
            let plugin = (action == plugin_actions::PLUGIN_ACTION_NAME)
                .then(|| plugin_actions::plugin_action_target(&args))
                .flatten()
                .map(|(plugin, _)| plugin);
            let (source, line) = binding_source(provenance, &table_path, binding, plugin, files);
            rows.push(Row {
                table: table.clone(),
                keys: lead
                    .as_ref()
                    .map_or_else(|| binding.clone(), |lead| format!("{lead} {binding}")),
                source,
                line,
                action,
                args,
            });
        }
    }
    rows
}

/// The layer that set a binding (`defaults`, a layer's file name) with the
/// line of that file that sets it, or the plugin that contributed it.
fn binding_source(
    provenance: &ConfigProvenance,
    table_path: &str,
    binding: &str,
    plugin: Option<&str>,
    files: &mut LayerFiles<'_>,
) -> (String, Option<usize>) {
    let layer = binding_layer(provenance, table_path, binding)
        .and_then(|layer| provenance.layers.get(layer));
    match (layer, plugin) {
        (Some(LayerSource::Defaults), _) => ("defaults".to_owned(), None),
        (Some(LayerSource::Extended(path) | LayerSource::User(path)), _) => {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            );
            (name, files.line_of(path, table_path, binding))
        }
        (None, Some(plugin)) => (format!("plugin {plugin}"), None),
        (None, None) => ("plugin".to_owned(), None),
    }
}

/// `direction=vertical amount=5`, strings unquoted.
fn render_args(args: &BTreeMap<String, toml::Value>) -> String {
    args.iter()
        .map(|(key, value)| match value {
            toml::Value::String(s) => format!("{key}={s}"),
            other => format!("{key}={other}"),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The rows bound to the canonical action `filter`, or all of them.
fn bound_to(rows: Vec<Row>, filter: Option<&str>) -> Vec<Row> {
    rows.into_iter()
        .filter(|row| filter.is_none_or(|action| row.action == action))
        .collect()
}

/// A short command like `zoom` can name one end of `toggle-zoom`. Never
/// choose for the user between several matches such as `new-*`.
fn action_hint(action: &str) -> Option<&'static str> {
    use phux_config::vocab::{ACTION_NAMES, suggest_action};
    if let Some(name) = suggest_action(action) {
        return (name != action).then_some(name);
    }
    let mut matches = ACTION_NAMES.iter().copied().filter(|name| {
        name.split_once('-')
            .is_some_and(|(verb, noun)| action == verb || action == noun)
    });
    let name = matches.next()?;
    matches.next().is_none().then_some(name)
}

fn print_human(prefix: &str, prefix_source: &str, rows: &[Row], filter: Option<&str>) {
    crate::human::print_key_values(&[("Prefix", format!("{prefix} ({prefix_source})"))]);
    outln!();
    match filter {
        _ if !rows.is_empty() => keys_table(rows).print(),
        Some(action) => match action_hint(action) {
            Some(name) => outln!("unknown action {action}; try `phux config keys {name}`"),
            None => outln!("no key is bound to {action}"),
        },
        None => outln!("no key bindings"),
    }
}

/// The bindings as a table, each sourced to `file:line` where a config
/// file set it.
fn keys_table(rows: &[Row]) -> crate::human::Table {
    let mut table = crate::human::Table::new(&["KEY", "ACTION", "ARGS", "SOURCE"]);
    for row in rows {
        table.row([
            row.keys.clone(),
            row.action.clone(),
            render_args(&row.args),
            row.location(),
        ]);
    }
    table
}

fn print_json(
    prefix: &str,
    prefix_source: &str,
    rows: &[Row],
    skipped: &[BindingDiagnostic],
) -> ExitCode {
    let bindings: Vec<_> = rows
        .iter()
        .map(|row| {
            serde_json::json!({
                "table": row.table,
                "keys": row.keys,
                "action": row.action,
                "args": row.args,
                "source": row.source,
            })
        })
        .collect();
    let skipped: Vec<_> = skipped
        .iter()
        .map(|d| serde_json::json!({ "binding": d.binding, "error": d.error.to_string() }))
        .collect();
    crate::output::json(&serde_json::json!({
        "schema_version": 1,
        "prefix": { "keys": prefix, "source": prefix_source },
        "bindings": bindings,
        "skipped": skipped,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_names_only_suggest_unambiguous_actions() {
        assert_eq!(super::action_hint("split"), Some("split-pane"));
        assert_eq!(super::action_hint("zoom"), Some("toggle-zoom"));
        assert_eq!(super::action_hint("new"), None);
        assert_eq!(super::action_hint("toggle-zoom"), None);
    }

    fn rows_for(user: &str) -> Vec<Row> {
        let path = std::path::Path::new("/tmp/phux-keys-test/config.toml");
        let (cfg, provenance) = phux_config::parse_with_provenance(user, path).expect("parses");
        rows(
            &cfg.keybindings,
            &provenance,
            &mut LayerFiles::new(path, user),
        )
    }

    /// A binding from your file is sourced to the line that sets it,
    /// whether the file spells its table as a header or an inline table;
    /// a shipped one has no line.
    #[test]
    fn your_bindings_name_the_line_that_sets_them() {
        let rows = rows_for(
            "# mine\n[keybindings.global]\n\"M-Enter\" = \"toggle-zoom\"\n\n\
             [keybindings.modes]\nresize = { x = \"exit-mode\" }\n",
        );
        let global = rows.iter().find(|r| r.keys == "M-Enter").expect("global");
        assert_eq!(global.location(), "config.toml:3");
        let x = rows
            .iter()
            .find(|r| r.keys == "mode:resize x")
            .expect("mode key");
        assert_eq!(x.location(), "config.toml:6");
        let zoom = rows.iter().find(|r| r.keys == "C-a z").expect("shipped");
        assert_eq!(zoom.location(), "defaults");
        let lines = keys_table(&rows).lines();
        assert!(lines[0].starts_with("KEY "), "{lines:?}");
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("M-Enter") && l.ends_with("config.toml:3")),
            "{lines:#?}"
        );
    }

    /// tmux's `new-window` reads as `new-tab`, whether you bind it or ask
    /// which keys run it.
    #[test]
    fn an_older_action_name_reads_as_its_tab_name() {
        let rows = rows_for("[keybindings.global]\n\"M-n\" = \"new-window\"\n");
        let filter = Some(phux_config::vocab::canonical_action("new-window"));
        let bound = bound_to(rows, filter);
        assert!(bound.iter().all(|r| r.action == "new-tab"), "only new-tab");
        assert!(bound.iter().any(|r| r.keys == "M-n"), "yours, renamed");
        assert!(bound.iter().any(|r| r.keys == "C-a c"), "the shipped one");
    }

    #[test]
    fn shipped_bindings_are_attributed_to_the_defaults() {
        let rows = rows_for("");
        let zoom = rows.iter().find(|r| r.keys == "C-a z").expect("prefix z");
        assert_eq!(
            (zoom.action.as_str(), zoom.source.as_str()),
            ("toggle-zoom", "defaults")
        );
        let split = rows.iter().find(|r| r.keys == "C-a %").expect("prefix %");
        assert_eq!(render_args(&split.args), "direction=vertical");
    }

    #[test]
    fn your_bindings_name_your_file_and_unbound_keys_disappear() {
        let rows = rows_for(
            "[keybindings]\nprefix = \"C-b\"\n[keybindings.global]\n\"M-Enter\" = \"toggle-zoom\"\n\
             [keybindings.prefix-table]\nx = \"none\"\n",
        );
        let global = rows.iter().find(|r| r.keys == "M-Enter").expect("global");
        assert_eq!(
            (global.table.as_str(), global.source.as_str()),
            ("global", "config.toml")
        );
        assert!(rows.iter().any(|r| r.keys == "C-b z"), "prefix applies");
        assert!(!rows.iter().any(|r| r.keys == "C-b x"), "x unbound");
    }

    #[test]
    fn mode_bindings_read_mode_name_then_key_and_none_unbinds_one() {
        let rows = rows_for("[keybindings.modes.resize]\nh = \"none\"\nx = \"exit-mode\"\n");
        let j = rows
            .iter()
            .find(|r| r.keys == "mode:resize j")
            .expect("shipped j");
        assert_eq!(
            (j.table.as_str(), j.action.as_str(), j.source.as_str()),
            ("modes.resize", "resize-pane", "defaults")
        );
        assert_eq!(render_args(&j.args), "amount=1 direction=down");
        let x = rows
            .iter()
            .find(|r| r.keys == "mode:resize x")
            .expect("yours");
        assert_eq!(x.source, "config.toml");
        assert!(!rows.iter().any(|r| r.keys == "mode:resize h"), "h unbound");
        let enter = rows.iter().find(|r| r.keys == "C-a R").expect("prefix R");
        assert_eq!(render_args(&enter.args), "name=resize");
    }

    /// Rows after merging one plugin action that claims `keys`, as
    /// `run_config_keys` merges enabled manifests.
    fn rows_with_plugin_key(user: &str, keys: &str) -> Vec<Row> {
        let path = std::path::Path::new("/tmp/phux-keys-test/config.toml");
        let (cfg, provenance) = phux_config::parse_with_provenance(user, path).expect("parses");
        let mut keybindings = cfg.keybindings;
        plugin_actions::merge_plugin_bindings(
            &mut keybindings,
            &[plugin_actions::PluginActionEntry {
                plugin_id: "example.tools".to_owned(),
                plugin_name: "Tools".to_owned(),
                action_id: "summarize".to_owned(),
                title: "Summarize".to_owned(),
                keys: Some(keys.to_owned()),
            }],
        );
        rows(&keybindings, &provenance, &mut LayerFiles::new(path, user))
    }

    #[test]
    fn a_plugin_key_shows_its_plugin_unless_you_unbound_the_key() {
        let rows = rows_with_plugin_key("", "M-s");
        let row = rows.iter().find(|r| r.keys == "C-a M-s").expect("merged");
        assert_eq!(row.source, "plugin example.tools");
        assert_eq!(render_args(&row.args), "id=summarize plugin=example.tools");

        let rows =
            rows_with_plugin_key("[keybindings.prefix-table]\n\"M-S\" = \"none\"\n", "M-S-s");
        assert!(
            !rows.iter().any(|r| r.action == "plugin-action"),
            "a key you unbound stays unbound"
        );
    }
}
