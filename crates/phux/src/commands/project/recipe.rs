//! The `.phux/project.toml` recipe: parse, validate, and compile it into the
//! tabs that `phux project open` asks the server for in one request.
//!
//! Everything is checked before any process starts: unknown keys, ids,
//! split targets, the focus reference, working directories, and the
//! environment. Commands are argument vectors and never pass through a
//! shell, except for the fixed `sh -c` wrapper that drops a non-`exec`
//! pane back to a prompt when its command exits.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;

use phux_core::block::{Axis, LayoutNode, Share};

use crate::commands::verbs::share;
use crate::output::quoted;

/// A tab to make.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct TabPlan {
    pub(crate) name: String,
    /// Each leaf is an index into `panes`.
    pub(crate) layout: LayoutNode<usize>,
    pub(crate) panes: Vec<PanePlan>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct PanePlan {
    /// How a person finds it in the recipe.
    pub(crate) label: String,
    pub(crate) cwd: PathBuf,
    pub(crate) env: BTreeMap<String, String>,
    pub(crate) what: What,
}

/// What a pane shows.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum What {
    /// A command, or without one a shell.
    Program(Option<Vec<String>>),
    /// An integration of `phux launch`.
    Integration(String),
    /// A block of any other kind, and the options for its creator.
    Block {
        flavor: String,
        options: Option<serde_json::Value>,
    },
}

/// The largest recipe file read, in bytes.
pub(crate) const MAX_RECIPE_BYTES: u64 = 64 * 1024;
/// The most panes one recipe may start.
const MAX_PANES: usize = 64;
/// `$0` of the fallback wrapper, so `ps` shows where the shell came from.
const WRAPPER_ARGV0: &str = "phux-project";
/// Run the command, then replace the wrapper with the user's shell.
const WRAPPER_SCRIPT: &str = "\"$@\"; exec \"${SHELL:-/bin/sh}\"";

/// The recipe document. Unknown keys are refused, so a typo cannot silently
/// drop a pane.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Recipe {
    /// Environment for every pane; tabs and panes layer over it.
    #[serde(default)]
    env: BTreeMap<String, String>,
    /// `TAB.PANE` ids of the pane to focus. Default: the first pane.
    focus: Option<String>,
    /// The session's tabs, in order. Empty means one shell pane. Older
    /// recipes say `[[windows]]`.
    #[serde(default, alias = "windows")]
    tabs: Vec<RecipeTab>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecipeTab {
    /// Recipe-local reference for `focus`; never displayed.
    id: Option<String>,
    /// The tab's displayed name.
    name: Option<String>,
    /// Working directory for this tab's panes, relative to the root.
    cwd: Option<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    panes: Vec<RecipePane>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecipePane {
    /// Recipe-local reference for `focus` and `split.target`.
    id: Option<String>,
    /// Argument vector; absent starts the default shell.
    command: Option<Vec<String>>,
    /// Declared plugin integration; mutually exclusive with `command`.
    integration: Option<String>,
    /// A block of another kind than a terminal: `FLAVOR` or `CREATOR/FLAVOR`.
    block: Option<String>,
    /// What its creator is told, as `phux resource flavors` describes it.
    options: Option<serde_json::Value>,
    /// Make `command` the pane's top-level process: the pane closes when
    /// it exits instead of falling back to a shell.
    #[serde(default)]
    exec: bool,
    /// Working directory, relative to the root; overrides the tab's.
    cwd: Option<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    /// Where this pane goes. Required on every pane but a tab's first.
    split: Option<RecipeSplit>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecipeSplit {
    /// The id of an earlier pane in the same tab.
    target: String,
    direction: SplitDirection,
    /// Fraction of the split the target keeps, strictly between 0 and 1.
    ratio: Option<f32>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum SplitDirection {
    Right,
    Down,
}

/// Parse `text` without resolving anything against the filesystem.
pub(crate) fn parse(text: &str) -> Result<Recipe, String> {
    toml::from_str(text).map_err(|err| match err.message() {
        // `[[windows]]` is the older spelling of `[[tabs]]`.
        "duplicate field `tabs`" => "use [[tabs]] or [[windows]], not both".to_owned(),
        _ => format!("invalid project recipe: {err}"),
    })
}

/// The recipe a new checkout starts from (`phux project init`).
pub(crate) const STARTER: &str = "\
# phux project recipe. `phux project open` builds this session
# the first time; reopening a live session never reruns it. Commands run
# only after you approve these exact bytes (`phux project trust`).

[[tabs]]
name = \"code\"
panes = [
  { id = \"editor\", command = [\"sh\", \"-c\", \"exec ${EDITOR:-vi} .\"] },
  { split = { target = \"editor\", direction = \"right\", ratio = 0.6 } },
]

[[tabs]]
name = \"shell\"
";

/// Check `recipe` and compile it for the canonical `root`. `None` compiles the
/// no-recipe default: one shell at the root.
pub(crate) fn compile(recipe: Option<&Recipe>, root: &Path) -> Result<Vec<TabPlan>, String> {
    let empty = Recipe {
        env: BTreeMap::new(),
        focus: None,
        tabs: Vec::new(),
    };
    let recipe = recipe.unwrap_or(&empty);
    check_env(&recipe.env, "the recipe")?;
    let focus = parse_focus(recipe.focus.as_deref())?;

    let mut windows = Vec::new();
    let mut tab_ids = HashSet::new();
    let mut panes_total = 0usize;
    let mut focused = false;
    for (index, window) in recipe.tabs.iter().enumerate() {
        let label = tab_label(window, index);
        if let Some(id) = &window.id {
            check_id(id, &label)?;
            if !tab_ids.insert(id.as_str()) {
                return Err(format!(
                    "{label}: duplicate tab id {id}",
                    id = crate::output::quoted(id)
                ));
            }
        }
        check_env(&window.env, &label)?;
        let wants_focus = focus
            .as_ref()
            .is_some_and(|(win, _)| window.id.as_deref() == Some(win.as_str()));
        let focus_pane = wants_focus
            .then(|| focus.as_ref().map(|(_, pane)| pane.as_str()))
            .flatten();
        let compiled = compile_window(recipe, window, &label, root, focus_pane)?;
        panes_total += compiled.panes.len();
        focused |= focus_pane.is_some();
        windows.push(compiled);
    }
    if let Some((win, pane)) = &focus
        && !focused
    {
        return Err(format!(
            "focus {} names no tab and pane with those ids",
            crate::output::quoted(format!("{win}.{pane}"))
        ));
    }
    if windows.is_empty() {
        windows.push(default_window(recipe, root)?);
        panes_total = 1;
    }
    if panes_total > MAX_PANES {
        return Err(format!(
            "the recipe starts {panes_total} panes; the limit is {MAX_PANES}"
        ));
    }
    Ok(windows)
}

fn tab_label(tab: &RecipeTab, index: usize) -> String {
    match (&tab.id, &tab.name) {
        (Some(id), _) => format!("tab {}", quoted(id)),
        (None, Some(name)) => format!("tab {}", quoted(name)),
        (None, None) => format!("tab {}", index + 1),
    }
}

/// One shell pane at the root, carrying the recipe-wide environment.
fn default_window(recipe: &Recipe, root: &Path) -> Result<TabPlan, String> {
    let label = "the default pane";
    Ok(TabPlan {
        name: "shell".to_owned(),
        layout: LayoutNode::Leaf(0),
        panes: vec![PanePlan {
            label: label.to_owned(),
            cwd: resolve_cwd(root, None, label)?,
            env: recipe.env.clone(),
            what: What::Program(None),
        }],
    })
}

fn compile_window(
    recipe: &Recipe,
    window: &RecipeTab,
    label: &str,
    root: &Path,
    focus_pane: Option<&str>,
) -> Result<TabPlan, String> {
    // A tab with no panes is one shell, the same as `panes = [{}]`.
    let shell = [RecipePane::default()];
    let panes = if window.panes.is_empty() {
        &shell[..]
    } else {
        &window.panes
    };
    compile_panes(recipe, window, panes, label, root, focus_pane)
}

fn compile_panes(
    recipe: &Recipe,
    window: &RecipeTab,
    panes: &[RecipePane],
    label: &str,
    root: &Path,
    focus_pane: Option<&str>,
) -> Result<TabPlan, String> {
    let mut ids: BTreeMap<&str, usize> = BTreeMap::new();
    let mut layout = LayoutNode::Leaf(0);
    let mut compiled = Vec::with_capacity(panes.len());
    for (index, pane) in panes.iter().enumerate() {
        let pane_label = pane.id.as_ref().map_or_else(
            || format!("{label} pane {}", index + 1),
            |id| format!("{label} pane {}", quoted(id)),
        );
        check_env(&pane.env, &pane_label)?;
        place_pane(&mut layout, &ids, pane, index, &pane_label)?;
        if let Some(id) = &pane.id {
            check_id(id, &pane_label)?;
            if ids.insert(id.as_str(), index).is_some() {
                return Err(format!(
                    "{label}: duplicate pane id {id}",
                    id = crate::output::quoted(id)
                ));
            }
        }
        compiled.push(compile_pane(recipe, window, pane, pane_label, root)?);
    }
    if let Some(id) = focus_pane.filter(|id| !ids.contains_key(id)) {
        return Err(format!(
            "focus names pane {}, which {label} does not have",
            quoted(id)
        ));
    }
    let name = window
        .name
        .clone()
        .or_else(|| window.id.clone())
        .unwrap_or_else(|| default_window_name(&panes[0]));
    Ok(TabPlan {
        name,
        layout,
        panes: compiled,
    })
}

fn compile_pane(
    recipe: &Recipe,
    window: &RecipeTab,
    pane: &RecipePane,
    label: String,
    root: &Path,
) -> Result<PanePlan, String> {
    let mut env = recipe.env.clone();
    env.extend(window.env.clone());
    env.extend(pane.env.clone());
    let cwd = resolve_cwd(root, pane.cwd.as_deref().or(window.cwd.as_deref()), &label)?;
    let what = what(pane, &label)?;
    Ok(PanePlan {
        label,
        cwd,
        env,
        what,
    })
}

fn what(pane: &RecipePane, label: &str) -> Result<What, String> {
    let runs = pane.command.is_some() || pane.exec;
    if let Some(flavor) = &pane.block {
        if runs || pane.integration.is_some() || pane.cwd.is_some() || !pane.env.is_empty() {
            return Err(format!(
                "{label}: a `block` takes `options` and nothing to run"
            ));
        }
        let (flavor, options) = (flavor.clone(), pane.options.clone());
        return Ok(What::Block { flavor, options });
    }
    if pane.options.is_some() {
        return Err(format!("{label}: `options` needs a `block`"));
    }
    let Some(integration) = &pane.integration else {
        return pane_command(pane, label).map(What::Program);
    };
    if runs {
        return Err(format!(
            "{label}: `integration` cannot be combined with `command` or `exec`"
        ));
    }
    if integration.is_empty() || integration.contains('\0') {
        return Err(format!(
            "{label}: `integration` must name a declared integration"
        ));
    }
    Ok(What::Integration(integration.clone()))
}

/// Splice pane `index` into `layout` beside its split target. The first pane
/// is the layout's seed and must not split; every later one must.
fn place_pane(
    layout: &mut LayoutNode<usize>,
    ids: &BTreeMap<&str, usize>,
    pane: &RecipePane,
    index: usize,
    label: &str,
) -> Result<(), String> {
    match (&pane.split, index) {
        (None, 0) => Ok(()),
        (Some(_), 0) => Err(format!(
            "{label}: the first pane in a tab has nothing to split; remove `split`"
        )),
        (None, _) => Err(format!(
            "{label}: every pane after the first needs `split = {{ target, direction }}`"
        )),
        (Some(split), _) => {
            let Some(&target) = ids.get(split.target.as_str()) else {
                return Err(format!(
                    "{label}: split target {} is not an earlier pane in this tab",
                    crate::output::quoted(&split.target)
                ));
            };
            let ratio = split.ratio.unwrap_or(0.5);
            if !(ratio > 0.0 && ratio < 1.0) {
                return Err(format!(
                    "{label}: split ratio {ratio} must be strictly between 0 and 1"
                ));
            }
            let axis = match split.direction {
                SplitDirection::Right => Axis::Row,
                SplitDirection::Down => Axis::Column,
            };
            if splice(layout, target, index, axis, share(ratio)) {
                Ok(())
            } else {
                Err(format!("{label}: split target was not placed"))
            }
        }
    }
}

fn splice(
    node: &mut LayoutNode<usize>,
    target: usize,
    new: usize,
    axis: Axis,
    part: Share,
) -> bool {
    match node {
        LayoutNode::Leaf(pane) if *pane == target => {
            let (kept, added) = (LayoutNode::Leaf(target), LayoutNode::Leaf(new));
            *node = LayoutNode::split(axis, part, kept, added);
            true
        }
        LayoutNode::Leaf(_) => false,
        LayoutNode::Split(split) => {
            splice(&mut split.first, target, new, axis, part)
                || splice(&mut split.second, target, new, axis, part)
        }
    }
}

/// The argv a pane spawns: absent for the default shell, the command itself
/// under `exec`, otherwise the command followed by the user's shell.
fn pane_command(pane: &RecipePane, label: &str) -> Result<Option<Vec<String>>, String> {
    let Some(argv) = &pane.command else {
        if pane.exec {
            return Err(format!("{label}: `exec = true` needs a `command`"));
        }
        return Ok(None);
    };
    if argv.first().is_none_or(String::is_empty) {
        return Err(format!("{label}: `command` must name a program"));
    }
    if argv.iter().any(|arg| arg.contains('\0')) {
        return Err(format!("{label}: `command` contains a NUL byte"));
    }
    if pane.exec {
        return Ok(Some(argv.clone()));
    }
    let mut wrapped = vec![
        "/bin/sh".to_owned(),
        "-c".to_owned(),
        WRAPPER_SCRIPT.to_owned(),
        WRAPPER_ARGV0.to_owned(),
    ];
    wrapped.extend(argv.iter().cloned());
    Ok(Some(wrapped))
}

fn default_window_name(first: &RecipePane) -> String {
    first
        .command
        .as_ref()
        .and_then(|argv| argv.first())
        .and_then(|program| Path::new(program).file_name())
        .map_or_else(
            || "shell".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        )
}

/// An absolute working directory that exists, from a root-relative (or
/// absolute) `cwd`.
fn resolve_cwd(root: &Path, cwd: Option<&str>, label: &str) -> Result<PathBuf, String> {
    let path = cwd.map_or_else(|| root.to_path_buf(), |cwd| root.join(cwd));
    let resolved: PathBuf = path
        .canonicalize()
        .map_err(|err| format!("{label}: working directory {}: {err}", path.display()))?;
    if !resolved.is_dir() {
        return Err(format!(
            "{label}: working directory {} is not a directory",
            resolved.display()
        ));
    }
    Ok(resolved)
}

/// Ids are recipe-local references: ASCII letters, digits, `-`, `_`.
fn check_id(id: &str, label: &str) -> Result<(), String> {
    if !id.is_empty()
        && id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return Ok(());
    }
    Err(format!(
        "{label}: id {id} must be non-empty ASCII letters, digits, `-`, or `_`",
        id = crate::output::quoted(id)
    ))
}

/// `PHUX_*` belongs to phux (a recipe must not repoint `PHUX_SOCKET`).
fn check_env(env: &BTreeMap<String, String>, label: &str) -> Result<(), String> {
    for (key, value) in env {
        if key.is_empty() || key.contains('=') || key.contains('\0') || value.contains('\0') {
            return Err(format!(
                "{label}: invalid environment variable {key}",
                key = crate::output::quoted(key)
            ));
        }
        if key.starts_with("PHUX_") {
            return Err(format!(
                "{label}: {key} is reserved for phux and cannot be set by a recipe"
            ));
        }
    }
    Ok(())
}

fn parse_focus(focus: Option<&str>) -> Result<Option<(String, String)>, String> {
    let Some(focus) = focus else {
        return Ok(None);
    };
    let Some((tab, pane)) = focus.split_once('.') else {
        return Err(format!(
            "focus {focus} must be TAB.PANE ids",
            focus = crate::output::quoted(focus)
        ));
    };
    check_id(tab, "focus")?;
    check_id(pane, "focus")?;
    Ok(Some((tab.to_owned(), pane.to_owned())))
}

#[cfg(test)]
mod tests;
