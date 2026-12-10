//! Existing package manager: staged builds, immutable revisions and exact locks.
pub(in crate::commands) mod bundled;
mod confirm;
mod fetch;
mod git;
mod observation;
pub(in crate::commands) use observation::{PackageEvidence, observe_packages};
mod remove;
pub(super) use remove::run_remove;
mod restore;
mod source;
mod store;
mod update;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use phux_config::plugin::{self, PluginManifest};
use phux_plugin::{CommandSpec, PluginActionOutcome, run_command_spec};

use super::lock::{self, PluginLockEntry, PluginLockFile, read_lockfile, upsert_entry};
use super::{fail, publication, registry, state};
use confirm::confirm_remote_build;
use fetch::{PinCheck, StagingGuard, fetch_into_staging, locate_fetched_root, seal_git_checkout};
use source::{InstallSource, classify_source};

const BUILD_TIMEOUT: Duration = Duration::from_secs(300);

pub(super) fn hash_local_tree(root: &Path) -> Result<String, String> {
    store::hash_tree(root)
}

pub(super) fn run_install(
    reference: &str,
    rev: Option<&str>,
    subdir: Option<&str>,
    disabled: bool,
    yes: bool,
    json: bool,
) -> ExitCode {
    let runtime = match crate::commands::cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return code,
    };
    match install(&runtime, reference, rev, subdir, !disabled, yes, json) {
        Ok(code) => code,
        Err(err) => fail(json, &err),
    }
}

pub(super) fn run_update(name: Option<&str>, latest: bool, yes: bool, json: bool) -> ExitCode {
    let runtime = match crate::commands::cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return code,
    };
    match update::update(&runtime, name, latest, yes, json) {
        Ok(code) => code,
        Err(err) => fail(json, &err),
    }
}

pub(super) fn run_restore(name: Option<&str>, yes: bool, json: bool) -> ExitCode {
    let runtime = match crate::commands::cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return code,
    };
    match restore::restore(&runtime, name, yes, json) {
        Ok(code) => code,
        Err(err) => fail(json, &err),
    }
}

fn install(
    runtime: &tokio::runtime::Runtime,
    reference: &str,
    rev: Option<&str>,
    subdir: Option<&str>,
    enabled: bool,
    yes: bool,
    json: bool,
) -> Result<ExitCode, String> {
    let plugins = plugins_data_dir()?;
    let mut lock = read_lockfile(&plugins)?;
    let before_lock = lock.clone();
    let classified = classify_source(reference, rev, subdir)?;
    let mut staged = prepare_install(runtime, &plugins, &classified.source, &lock, yes)?;
    let (manifest, entry) = publish_staged(&plugins, &classified.source, &mut staged)?;
    let directory = manifest.plugin_root.clone();
    upsert_entry(&mut lock, entry);
    let (doc, configured) = registry::prepare_managed_entry(manifest, Some(enabled), None, true)?;
    publication::publish(&plugins, doc, &lock, before_lock)?;
    Ok(report_install(
        &configured,
        &directory,
        &classified,
        &staged,
        json,
    ))
}

fn prepare_install(
    runtime: &tokio::runtime::Runtime,
    plugins: &Path,
    source: &InstallSource,
    lock: &PluginLockFile,
    yes: bool,
) -> Result<StagedPlugin, String> {
    let mut staged = fetch_tree(source, plugins, &source.source_ref(), None)?;
    if lock
        .plugins
        .iter()
        .any(|entry| entry.id == staged.manifest.id)
    {
        return Err(format!(
            "plugin {} is already installed; run `phux plugin update {}` to refresh it",
            staged.manifest.id, staged.manifest.id
        ));
    }
    build_staged(runtime, source, &mut staged, None, yes)?;
    state::migrate(&staged.root, &staged.manifest.id)?;
    Ok(staged)
}

fn report_install(
    configured: &registry::RegistryEntry,
    directory: &Path,
    classified: &source::ClassifiedSource,
    staged: &StagedPlugin,
    json: bool,
) -> ExitCode {
    if json {
        return crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "installed": {
                "id": configured.manifest.id, "version": configured.manifest.version,
                "dir": directory, "source": classified.source.kind().to_string(),
                "ref": classified.source.source_ref(), "branch": classified.source.branch(),
                "subdir": classified.source.subdir(), "rev": staged.resolved_rev,
                "note": classified.note, "enabled": configured.enabled,
            }
        }));
    }
    outln!(
        "installed {} {} -> {} ({})",
        configured.manifest.id,
        configured.manifest.version,
        directory.display(),
        if configured.enabled {
            "enabled"
        } else {
            "disabled"
        }
    );
    ExitCode::SUCCESS
}

struct StagedPlugin {
    staging: StagingGuard,
    root: PathBuf,
    manifest: PluginManifest,
    resolved_rev: Option<String>,
    source_digest: String,
}

fn fetch_tree(
    source: &InstallSource,
    plugins: &Path,
    reference: &str,
    pin: Option<PinCheck<'_>>,
) -> Result<StagedPlugin, String> {
    let staging = StagingGuard::claim(plugins);
    let resolved_rev = fetch_into_staging(source, staging.path())?;
    let root = locate_fetched_root(staging.path(), source.subdir())?;
    if matches!(source, InstallSource::Git { .. }) {
        let rev = resolved_rev
            .as_deref()
            .ok_or("git fetch did not resolve a commit")?;
        seal_git_checkout(staging.path(), &root, rev, pin)?;
    }
    // Also rejects symlinks and special files in local tarballs.
    let source_digest = store::hash_tree(&root)?;
    let manifest = load_fetched_manifest(&root, reference)?;
    Ok(StagedPlugin {
        staging,
        root,
        manifest,
        resolved_rev,
        source_digest,
    })
}

fn build_staged(
    runtime: &tokio::runtime::Runtime,
    source: &InstallSource,
    staged: &mut StagedPlugin,
    approved: Option<&str>,
    yes: bool,
) -> Result<(), String> {
    if matches!(source, InstallSource::Git { .. }) {
        confirm_remote_build(&staged.manifest, approved, yes, approved.is_some())?;
    }
    run_build_steps(runtime, &staged.manifest)?;
    let built = load_fetched_manifest(&staged.root, &source.source_ref())?;
    if built.id != staged.manifest.id {
        return Err("build changed the plugin id; refusing publication".to_owned());
    }
    if lock::hash_build_steps(&built.build) != lock::hash_build_steps(&staged.manifest.build) {
        return Err("build changed its approved build steps; refusing publication".to_owned());
    }
    staged.manifest = built;
    Ok(())
}

fn publish_staged(
    plugins: &Path,
    source: &InstallSource,
    staged: &mut StagedPlugin,
) -> Result<(PluginManifest, PluginLockEntry), String> {
    let (directory, digest) = store::publish(
        plugins,
        &staged.manifest.id,
        &staged.root,
        &mut staged.staging,
    )?;
    let manifest = load_fetched_manifest(&directory, &source.source_ref())?;
    let entry = lock_entry(plugins, &directory, source, staged, digest)?;
    Ok((manifest, entry))
}

fn lock_entry(
    plugins: &Path,
    directory: &Path,
    source: &InstallSource,
    staged: &StagedPlugin,
    digest: String,
) -> Result<PluginLockEntry, String> {
    Ok(PluginLockEntry {
        id: staged.manifest.id.clone(),
        source: source.kind(),
        source_ref: source.source_ref(),
        branch: source.branch(),
        subdir: source.subdir().map(str::to_owned),
        rev: staged.resolved_rev.clone(),
        build_steps: lock::hash_build_steps(&staged.manifest.build),
        source_digest: Some(staged.source_digest.clone()),
        content_digest: Some(digest),
        legacy_snapshot: false,
        directory: Some(
            directory
                .strip_prefix(plugins)
                .map_err(|err| err.to_string())?
                .to_string_lossy()
                .into_owned(),
        ),
    })
}

fn targets(lock: &PluginLockFile, name: Option<&str>) -> Result<Vec<usize>, String> {
    name.map_or_else(
        || Ok((0..lock.plugins.len()).collect()),
        |name| {
            lock.plugins
                .iter()
                .position(|entry| entry.id == name)
                .map(|index| vec![index])
                .ok_or_else(|| format!("plugin {name} is not recorded in plugins.lock"))
        },
    )
}

/// Resolve only canonical v2 addresses; never trust a lock-provided arbitrary path.
pub(super) fn validate_lock_identity(entry: &PluginLockEntry) -> Result<(), String> {
    if entry.legacy_snapshot && (entry.directory.is_some() || entry.content_digest.is_some()) {
        return Err(format!(
            "conflicting legacy and exact revision evidence for {}",
            entry.id
        ));
    }
    locked_directory(Path::new("."), entry).map(|_| ())
}

fn locked_directory(plugins: &Path, entry: &PluginLockEntry) -> Result<Option<PathBuf>, String> {
    let (directory, digest) = match (&entry.directory, &entry.content_digest) {
        (Some(directory), Some(digest)) => (directory, digest),
        (None, None) if entry.legacy_snapshot && entry.source_digest.is_none() => return Ok(None),
        _ => {
            return Err(format!(
                "incomplete immutable revision identity for {}",
                entry.id
            ));
        }
    };
    if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("invalid content digest for {}", entry.id));
    }
    let path = store::revision_path(plugins, &entry.id, digest);
    if path.strip_prefix(plugins).map_err(|err| err.to_string())? != Path::new(directory) {
        return Err(format!("invalid immutable revision path for {}", entry.id));
    }
    Ok(Some(path))
}

pub(super) fn verify_lock_revisions(
    plugins: &Path,
    before: &PluginLockFile,
    after: &PluginLockFile,
) -> Result<(), String> {
    for entry in &after.plugins {
        if before.plugins.iter().any(|old| old == entry) {
            continue;
        }
        let root = locked_directory(plugins, entry)?
            .ok_or("publication journal lacks immutable revision identity")?;
        store::durable_revision(
            plugins,
            &root,
            entry.content_digest.as_deref().ok_or("missing digest")?,
        )?;
        if load_fetched_manifest(&root, &entry.source_ref)?.id != entry.id {
            return Err("publication journal revision identity mismatch".to_owned());
        }
    }
    Ok(())
}

fn previous_manifest(plugins: &Path, entry: &PluginLockEntry) -> Result<PathBuf, String> {
    if let Some(dir) = locked_directory(plugins, entry)? {
        return checked_previous(dir.join("phux-plugin.toml"), &entry.id);
    }
    // Released v1 directory encoding: lookup only, never a publication target.
    let legacy: String = entry
        .id
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                ch
            } else {
                '-'
            }
        })
        .collect();
    checked_previous(plugins.join(legacy).join("phux-plugin.toml"), &entry.id)
}

fn checked_previous(path: PathBuf, expected_id: &str) -> Result<PathBuf, String> {
    if let Ok(manifest) = plugin::load_plugin_manifest(&path)
        && manifest.id != expected_id
    {
        return Err(format!(
            "previous package identity conflict at {}: found {}, expected {}; source retained",
            path.display(),
            manifest.id,
            expected_id
        ));
    }
    Ok(path)
}

fn plugins_data_dir() -> Result<PathBuf, String> {
    let dir = plugin::installed_dir()
        .ok_or("cannot resolve the phux data dir: neither XDG_DATA_HOME nor HOME is set")?;
    phux_config::production::refuse_dev_on_production_state(&dir)?;
    std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    Ok(dir)
}

fn load_fetched_manifest(root: &Path, reference: &str) -> Result<PluginManifest, String> {
    plugin::load_plugin_manifest(root)
        .map_err(|err| format!("fetched plugin from {reference} failed validation: {err}"))
}

fn run_build_steps(
    runtime: &tokio::runtime::Runtime,
    manifest: &PluginManifest,
) -> Result<(), String> {
    for (index, step) in manifest.build.iter().enumerate() {
        if !plugin::platforms_allow(step.platforms.as_deref()) {
            continue;
        }
        let label = format!("build step {} ({})", index + 1, step.command.join(" "));
        let spec = CommandSpec {
            argv: step.command.clone(),
            cwd: Some(manifest.plugin_root.clone()),
            env: vec![
                ("PHUX_PLUGIN_ID".to_owned(), manifest.id.clone()),
                (
                    "PHUX_PLUGIN_ROOT".to_owned(),
                    manifest.plugin_root.display().to_string(),
                ),
                (
                    "PHUX_PLUGIN_STATE".to_owned(),
                    phux_plugin::paths::default_plugin_state_dir(&manifest.id)
                        .display()
                        .to_string(),
                ),
            ],
            timeout: Some(BUILD_TIMEOUT),
        };
        let output = runtime
            .block_on(run_command_spec(spec))
            .map_err(|err| format!("{label} could not run: {err}"))?;
        if output.outcome == PluginActionOutcome::TimedOut {
            return Err(format!(
                "{label} timed out after {}s",
                BUILD_TIMEOUT.as_secs()
            ));
        }
        if output.exit_code != Some(0) {
            return Err(format!(
                "{label} failed with exit code {}\nstdout: {}\nstderr: {}",
                output
                    .exit_code
                    .map_or_else(|| "unknown".to_owned(), |code| code.to_string()),
                output.stdout.trim(),
                output.stderr.trim()
            ));
        }
    }
    Ok(())
}
