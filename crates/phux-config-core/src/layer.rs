//! Layered config resolution and merge.
//!
//! A file may declare `extends = ["path-or-name"]`. The effective config is
//! the caller's embedded defaults <- extended layers (depth-first, listed
//! order) <- the declaring file, merged recursively; a key `x-append` holding an array
//! appends to `x` instead of replacing it. Resolution is depth-bounded and
//! acyclic, a diamond layer merges once at its first position, and every
//! failure names the offending file. The fold records which layer set each
//! leaf (and each array element) for `phux config show --layers`.

use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::ConfigError;

/// Maximum `extends` nesting below the root config file (whose layers sit at
/// depth 1).
pub const MAX_EXTENDS_DEPTH: usize = 4;

const EXTENDS_KEY: &str = "extends";
const APPEND_SUFFIX: &str = "-append";

mod provenance;
use provenance::{Recorder, finalize_keys};

const DEFAULTS_DISPLAY_PATH: &str = "<embedded default.toml>";

/// One layer of the resolved config stack, in merge order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayerSource {
    /// The caller's embedded defaults; always first.
    Defaults,
    /// A layer file pulled in via `extends`.
    Extended(PathBuf),
    /// The root config file; always last.
    User(PathBuf),
}

impl LayerSource {
    /// The on-disk path of this layer (the embedded defaults have none).
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::Defaults => None,
            Self::Extended(p) | Self::User(p) => Some(p),
        }
    }
}

/// Provenance of one effective leaf key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyOrigin {
    /// Index into [`ConfigProvenance::layers`] of the layer that last set
    /// (or appended to) this key.
    pub layer: usize,
    /// For arrays, the contributing layer of each element.
    pub elements: Option<Vec<usize>>,
}

/// Which layer set each effective leaf key. Keys are dotted TOML addresses,
/// non-bare segments double-quoted (`keybindings.prefix-table."%"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigProvenance {
    /// The resolved layer stack in merge order.
    pub layers: Vec<LayerSource>,
    /// Dotted leaf path -> origin, sorted by path.
    pub keys: BTreeMap<String, KeyOrigin>,
}

/// Top-level arrays whose elements carry a `manifest` path. A relative
/// manifest in a shared layer is made absolute against that layer's
/// directory, since `[[plugins]]` otherwise resolve against the user's file.
const MANIFEST_ARRAY_KEYS: [&str; 2] = ["plugins", "plugins-append"];
/// Tables whose entries a later layer replaces whole instead of merging: a
/// rebound key must not inherit arguments from the binding it replaces.
const WHOLE_ENTRY_TABLES: [&str; 2] = ["keybindings.prefix-table", "keybindings.global"];

/// Parse `input` as a plain TOML table.
///
/// # Errors
///
/// [`ConfigError::Parse`] for invalid TOML.
pub fn parse_table(input: &str, path: &Path) -> Result<toml::Table, ConfigError> {
    toml::from_str(input).map_err(|e| ConfigError::parse(path, input, e.span(), e.message()))
}

/// Merge the full layer stack (`defaults`, `extends` layers, `user_input`)
/// and record provenance.
///
/// `path` anchors relative `extends` entries; with no `extends`, no I/O
/// occurs. `max_read_bytes` bounds `user_input` plus every inherited file,
/// the embedded defaults excluded. `max_file_bytes`, when set, refuses an
/// inherited file that is not a regular file or that yields more bytes.
///
/// # Errors
///
/// [`ConfigError::Parse`] for invalid TOML in any layer;
/// [`ConfigError::LayerRead`] / [`ConfigError::LayerCycle`] /
/// [`ConfigError::Layer`] for resolution and `-append` failures.
pub fn merged_layers(
    defaults: &str,
    user_input: &str,
    path: &Path,
) -> Result<(toml::Table, ConfigProvenance), ConfigError> {
    merged_with_budget(defaults, user_input, path, None, None)
}

/// Merge layers with aggregate and per-file read limits.
///
/// # Errors
/// Returns config syntax, inheritance, or read-limit errors.
pub fn merged_with_budget(
    defaults: &str,
    user_input: &str,
    path: &Path,
    max_read_bytes: Option<usize>,
    max_file_bytes: Option<u64>,
) -> Result<(toml::Table, ConfigProvenance), ConfigError> {
    let defaults_path = Path::new(DEFAULTS_DISPLAY_PATH);
    let default_table = parse_table(defaults, defaults_path)?;
    let stack = resolve_user_stack(user_input, path, max_read_bytes, max_file_bytes, false)?;

    let mut layers = vec![LayerSource::Defaults];
    let mut recorded = BTreeMap::new();
    // Fold the defaults from an empty base so their keys are recorded too.
    let mut merged = merge_layer(
        toml::Table::new(),
        default_table,
        defaults_path,
        "",
        &mut Recorder {
            layer: 0,
            keys: &mut recorded,
        },
    )?;

    // `resolve_user_stack` always ends with the root (user) file.
    let last = stack.layers.len().saturating_sub(1);
    for (i, (layer_path, table)) in stack.layers.into_iter().enumerate() {
        let layer_idx = layers.len();
        layers.push(if i == last {
            LayerSource::User(layer_path.clone())
        } else {
            LayerSource::Extended(layer_path.clone())
        });
        merged = merge_layer(
            merged,
            table,
            &layer_path,
            "",
            &mut Recorder {
                layer: layer_idx,
                keys: &mut recorded,
            },
        )?;
    }

    let mut keys = BTreeMap::new();
    finalize_keys(&merged, &recorded, "", &mut keys);
    Ok((merged, ConfigProvenance { layers, keys }))
}

/// Layers in merge order, root last. `texts` is set only when requested.
pub(super) struct ResolvedLayers {
    layers: Vec<(PathBuf, toml::Table)>,
    texts: Vec<(PathBuf, String)>,
}

/// Resolve `user_input` into merge order, root last, with `extends` consumed.
pub(super) fn resolve_user_stack(
    user_input: &str,
    path: &Path,
    max_read_bytes: Option<usize>,
    max_file_bytes: Option<u64>,
    keep_texts: bool,
) -> Result<ResolvedLayers, ConfigError> {
    let mut budget = ReadBudget {
        remaining: max_read_bytes,
        max_file: max_file_bytes,
    };
    budget.consume(user_input.len(), path, path)?;
    let root = parse_table(user_input, path)?;
    // The root is on the chain, so extending the user's own file is a cycle.
    let mut resolver = LayerResolver {
        visiting: vec![canonical(path)],
        seen: HashSet::new(),
        out: Vec::new(),
        texts: Vec::new(),
        keep_texts,
        budget,
    };
    resolver.push(path, user_input, root, 0)?;
    Ok(ResolvedLayers {
        layers: resolver.out,
        texts: resolver.texts,
    })
}

/// Depth-first post-order walk: resolve `table`'s `extends` chain into
/// `out`, then push `table` itself.
struct LayerResolver {
    visiting: Vec<PathBuf>,
    seen: HashSet<PathBuf>,
    out: Vec<(PathBuf, toml::Table)>,
    texts: Vec<(PathBuf, String)>,
    keep_texts: bool,
    budget: ReadBudget,
}

impl LayerResolver {
    fn push(
        &mut self,
        path: &Path,
        text: &str,
        mut table: toml::Table,
        depth: usize,
    ) -> Result<(), ConfigError> {
        if let Some(value) = table.remove(EXTENDS_KEY) {
            if depth >= MAX_EXTENDS_DEPTH {
                return Err(ConfigError::Layer {
                    path: path.to_path_buf(),
                    message: format!(
                        "`extends` nesting exceeds the maximum depth of {MAX_EXTENDS_DEPTH}"
                    ),
                });
            }
            for entry in extends_entries(value, path)? {
                self.extend(path, &entry, depth + 1)?;
            }
        }
        if depth > 0 {
            let layer_dir = path.parent().unwrap_or_else(|| Path::new(""));
            absolutize_plugin_manifests(&mut table, layer_dir);
        }
        if self.keep_texts {
            self.texts.push((path.to_path_buf(), text.to_owned()));
        }
        self.out.push((path.to_path_buf(), table));
        Ok(())
    }

    fn extend(&mut self, parent: &Path, entry: &str, depth: usize) -> Result<(), ConfigError> {
        let path = resolve_entry(entry, parent);
        let canonical = canonical(&path);
        if self.visiting.contains(&canonical) {
            return Err(ConfigError::LayerCycle {
                layer: path,
                referenced_from: parent.to_path_buf(),
            });
        }
        // Diamond: first position wins.
        if !self.seen.insert(canonical.clone()) {
            return Ok(());
        }
        let contents =
            std::fs::read_to_string(&path).map_err(|err| layer_read_error(&path, parent, err))?;
        let table = parse_table(&contents, &path)?;
        self.visiting.push(canonical);
        self.push(&path, &contents, table, depth)?;
        self.visiting.pop();
        Ok(())
    }
}

/// Aggregate byte budget over the root input and each unique external layer.
struct ReadBudget {
    remaining: Option<usize>,
    /// When set, each layer must be a regular file of at most this many bytes.
    max_file: Option<u64>,
}

impl ReadBudget {
    fn consume(&mut self, bytes: usize, path: &Path, parent: &Path) -> Result<(), ConfigError> {
        let Some(remaining) = self.remaining else {
            return Ok(());
        };
        self.remaining = Some(remaining.checked_sub(bytes).ok_or_else(|| {
            layer_read_error(
                path,
                parent,
                std::io::Error::new(
                    std::io::ErrorKind::FileTooLarge,
                    "aggregate configuration byte budget exceeded",
                ),
            )
        })?);
        Ok(())
    }

    fn read(&mut self, path: &Path, parent: &Path) -> Result<String, ConfigError> {
        if let Some(max_file) = self.max_file {
            let text = sources::read_text(path, Some(max_file))
                .map_err(|err| layer_read_error(path, parent, err))?;
            self.consume(text.len(), path, parent)?;
            return Ok(text);
        }
        let Some(remaining) = self.remaining else {
            return std::fs::read_to_string(path)
                .map_err(|err| layer_read_error(path, parent, err));
        };
        let mut contents = Vec::new();
        let file = std::fs::File::open(path).map_err(|err| layer_read_error(path, parent, err))?;
        file.take(remaining.saturating_add(1) as u64)
            .read_to_end(&mut contents)
            .map_err(|err| layer_read_error(path, parent, err))?;
        self.consume(contents.len(), path, parent)?;
        String::from_utf8(contents).map_err(|err| {
            layer_read_error(
                path,
                parent,
                std::io::Error::new(std::io::ErrorKind::InvalidData, err),
            )
        })
    }
}

fn layer_read_error(path: &Path, parent: &Path, source: std::io::Error) -> ConfigError {
    ConfigError::LayerRead {
        layer: path.to_path_buf(),
        referenced_from: parent.to_path_buf(),
        source,
    }
}

/// Make relative `manifest` paths in [`MANIFEST_ARRAY_KEYS`] absolute under
/// `layer_dir`.
fn absolutize_plugin_manifests(table: &mut toml::Table, layer_dir: &Path) {
    for key in MANIFEST_ARRAY_KEYS {
        let Some(toml::Value::Array(entries)) = table.get_mut(key) else {
            continue;
        };
        for entry in entries {
            let Some(toml::Value::String(manifest)) = entry
                .as_table_mut()
                .and_then(|entry| entry.get_mut("manifest"))
            else {
                continue;
            };
            if !Path::new(manifest.as_str()).is_absolute() {
                *manifest = lexical_normalize(&layer_dir.join(manifest.as_str()))
                    .display()
                    .to_string();
            }
        }
    }
}

/// Fold `.` and `..` components lexically, without touching the filesystem.
fn lexical_normalize(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match out.components().next_back() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                // The parent of the root is the root.
                Some(Component::RootDir) => {}
                _ => out.push(".."),
            },
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Validate the `extends` value: an array of strings.
fn extends_entries(value: toml::Value, path: &Path) -> Result<Vec<String>, ConfigError> {
    let err = || ConfigError::Layer {
        path: path.to_path_buf(),
        message: "`extends` must be an array of strings (layer paths or names)".to_owned(),
    };
    let toml::Value::Array(items) = value else {
        return Err(err());
    };
    items
        .into_iter()
        .map(|item| match item {
            toml::Value::String(s) => Ok(s),
            _ => Err(err()),
        })
        .collect()
}

/// Map one `extends` entry to a layer path: absolute passes through, a path
/// or `.toml` name is relative to the declaring file, and a bare name `n`
/// means `layers/n.toml` beside it.
fn resolve_entry(entry: &str, declaring: &Path) -> PathBuf {
    let candidate = Path::new(entry);
    let resolved = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        let base = declaring.parent().unwrap_or_else(|| Path::new(""));
        let has_toml_suffix = candidate
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"));
        if entry.contains(std::path::MAIN_SEPARATOR) || entry.contains('/') || has_toml_suffix {
            base.join(candidate)
        } else {
            base.join("layers").join(format!("{entry}.toml"))
        }
    };
    rewrite_retired_distro_layer(&resolved)
}

/// `distros/herdr/herdr.toml` was renamed to `distros/starter/starter.toml`,
/// and configs baked the old absolute path: when the herdr layer is gone
/// but the starter sits beside it, load the starter.
fn rewrite_retired_distro_layer(path: &Path) -> PathBuf {
    if path.is_file() {
        return path.to_path_buf();
    }
    herdr_layer_to_starter(path)
        .filter(|starter| starter.is_file())
        .unwrap_or_else(|| path.to_path_buf())
}

/// Map `.../distros/herdr/herdr.toml` to `.../distros/starter/starter.toml`.
fn herdr_layer_to_starter(path: &Path) -> Option<PathBuf> {
    let herdr_dir = path.parent()?;
    let distros = herdr_dir.parent()?;
    let is_herdr = path.file_name()? == "herdr.toml"
        && herdr_dir.file_name()? == "herdr"
        && distros.file_name()? == "distros";
    is_herdr.then(|| distros.join("starter").join("starter.toml"))
}

/// Canonical identity for cycle / diamond detection, or the lexical path
/// when the file does not exist (the read reports that).
fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// Dotted path for `key` under `prefix`, double-quoting non-bare keys. Shared
/// with `phux_config::check` so its findings match provenance paths exactly.
#[must_use]
pub fn child_path(prefix: &str, key: &str) -> String {
    let is_bare = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    let segment = if is_bare {
        key.to_owned()
    } else {
        format!("\"{}\"", key.replace('\\', "\\\\").replace('"', "\\\""))
    };
    if prefix.is_empty() {
        segment
    } else {
        format!("{prefix}.{segment}")
    }
}

/// Recursively merge `overlay` (from `layer`) into `base`. Tables merge per
/// key, except the entries of [`WHOLE_ENTRY_TABLES`]; everything else, arrays
/// included, replaces. `x-append` appends to
/// `x`; appending to a non-array, a non-array append, or `x` beside
/// `x-append` in one table is an error naming `layer`.
fn merge_layer(
    mut base: toml::Table,
    overlay: toml::Table,
    layer: &Path,
    prefix: &str,
    recorder: &mut Recorder<'_>,
) -> Result<toml::Table, ConfigError> {
    let layer_err = |message: String| ConfigError::Layer {
        path: layer.to_path_buf(),
        message,
    };

    // Plain keys apply first so append order is deterministic.
    let mut appends: Vec<(String, toml::Value)> = Vec::new();
    let mut plain = toml::Table::new();
    for (key, value) in overlay {
        match key.strip_suffix(APPEND_SUFFIX) {
            Some(target) if !target.is_empty() => appends.push((target.to_owned(), value)),
            _ => {
                plain.insert(key, value);
            }
        }
    }
    for (target, _) in &appends {
        if plain.contains_key(target) {
            return Err(layer_err(format!(
                "both `{target}` and `{target}{APPEND_SUFFIX}` are set in the same layer; \
                 use one (`{target}` replaces, `{target}{APPEND_SUFFIX}` appends)"
            )));
        }
    }

    for (key, value) in plain {
        let path = child_path(prefix, &key);
        let merges_entries = !WHOLE_ENTRY_TABLES.contains(&prefix);
        match (base.remove(&key), value) {
            (Some(toml::Value::Table(b)), toml::Value::Table(o)) if merges_entries => {
                base.insert(
                    key,
                    toml::Value::Table(merge_layer(b, o, layer, &path, recorder)?),
                );
            }
            (_, toml::Value::Table(o)) => {
                // Merge against an empty base so nested `-append`
                // directives never leak into the final table.
                base.insert(
                    key,
                    toml::Value::Table(merge_layer(toml::Table::new(), o, layer, &path, recorder)?),
                );
            }
            (_, v) => {
                recorder.record_set(&path, &v);
                base.insert(key, v);
            }
        }
    }

    for (target, value) in appends {
        let path = child_path(prefix, &target);
        let toml::Value::Array(mut additions) = value else {
            return Err(layer_err(format!(
                "`{target}{APPEND_SUFFIX}` must be an array (it appends to the array `{target}`)"
            )));
        };
        let added = additions.len();
        match base.remove(&target) {
            None => {
                base.insert(target, toml::Value::Array(additions));
            }
            Some(toml::Value::Array(mut existing)) => {
                existing.append(&mut additions);
                base.insert(target, toml::Value::Array(existing));
            }
            Some(_) => {
                return Err(layer_err(format!(
                    "`{target}{APPEND_SUFFIX}` targets `{target}`, which is not an array"
                )));
            }
        }
        recorder.record_append(&path, added);
    }

    Ok(base)
}

mod sources;
pub use sources::{LoadedConfigSource, loaded_config_files, loaded_config_sources};

#[cfg(test)]
mod tests;
