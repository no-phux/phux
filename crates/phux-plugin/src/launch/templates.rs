/// One integration template as it was found on disk.
struct LoadedTemplate {
    plugin_id: String,
    plugin_root: PathBuf,
    path: PathBuf,
    /// Kept as a `Result`: listing skips a broken template, resolution may
    /// surface its error.
    template: Result<IntegrationTemplate, IntegrationError>,
}

/// Walk every enabled plugin's templates once, in config then filename
/// order.
fn load_templates(config_path: &Path) -> Result<Vec<LoadedTemplate>, LaunchError> {
    let mut out = Vec::new();
    for plugin in enabled_plugins(config_path)? {
        for path in template_paths(&plugin.plugin_root)? {
            let template = integration::load_integration_template(&path);
            out.push(LoadedTemplate {
                plugin_id: plugin.plugin_id.clone(),
                plugin_root: plugin.plugin_root.clone(),
                path,
                template,
            });
        }
    }
    // A declared profile owns its id even when it is broken: never mask a
    // configuration error behind the built-in fallback.
    for template in builtin_templates() {
        let declared = out.iter().any(|entry| {
            template_file_names(&entry.path, &template.id)
                || entry
                    .template
                    .as_ref()
                    .is_ok_and(|declared| declared.id == template.id)
        });
        if !declared {
            out.push(LoadedTemplate {
                plugin_id: BUILTIN_PLUGIN_ID.into(),
                plugin_root: PathBuf::new(),
                path: PathBuf::from(format!("{}.toml", template.id)),
                template: Ok(template),
            });
        }
    }
    Ok(out)
}

/// Owner id of the templates compiled into the binary.
const BUILTIN_PLUGIN_ID: &str = "phux.builtin";

include!(concat!(env!("OUT_DIR"), "/builtin_templates.rs"));

/// The `builtin/*.toml` templates, parsed once. One that fails to parse is a
/// build defect the crate's tests catch, and is skipped here.
fn parsed_builtins() -> &'static [IntegrationTemplate] {
    static PARSED: std::sync::OnceLock<Vec<IntegrationTemplate>> = std::sync::OnceLock::new();
    PARSED.get_or_init(|| {
        BUILTIN_TEMPLATES
            .iter()
            .filter_map(|text| {
                let mut template =
                    integration::parse_integration_template(text, Path::new("")).ok()?;
                template.template_path = PathBuf::new();
                Some(template)
            })
            .collect()
    })
}

/// The built-in templates as this host runs them: an `[acp]` program that
/// declares `install_paths` is pinned to the absolute path found now.
fn builtin_templates() -> Vec<IntegrationTemplate> {
    builtin_templates_at(
        std::env::var_os("PATH").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

fn builtin_templates_at(path: Option<&OsStr>, home: Option<&OsStr>) -> Vec<IntegrationTemplate> {
    parsed_builtins()
        .iter()
        .cloned()
        .map(|mut template| {
            if let Some(native) = template.native.as_mut() {
                native.pin_program(path, home);
            }
            template
        })
        .collect()
}

/// Every built-in integration's id and display name, in built-in order.
#[must_use]
pub fn builtin_integrations() -> Vec<(String, Option<String>)> {
    parsed_builtins()
        .iter()
        .map(|template| (template.id.clone(), template.display_name.clone()))
        .collect()
}

/// The executable a built-in integration's ACP program resolves to here.
///
/// Only a template that declares `install_paths` resolves: the first on
/// `PATH`, else the installer's location. Never a login shell.
#[must_use]
pub fn builtin_program_path(integration_id: &str) -> Option<PathBuf> {
    let native = parsed_builtins()
        .iter()
        .find(|template| template.id == integration_id)?
        .native
        .as_ref()
        .filter(|native| !native.install_paths.is_empty())?;
    integration::locate_program(
        &native.launch.command[0],
        &native.install_paths,
        std::env::var_os("PATH").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

/// The sign-in command for a resolved native launch, if its provider has one.
///
/// It is the provider's built-in `[acp] auth_args`, offered when the launch
/// runs that provider's own program (same file name, same arguments) and it
/// exists on this host. A wrapper or a customized argv gets none.
#[must_use]
pub fn auth_command(resolved: &ResolvedLaunch) -> Option<Vec<String>> {
    let provider = &resolved.native.as_ref()?.provider;
    let (executable, args) = resolved.argv.split_first()?;
    let acp = parsed_builtins()
        .iter()
        .filter_map(|template| template.native.as_ref())
        .find(|acp| acp.provider == *provider && !acp.auth_args.is_empty())?;
    let (program, program_args) = acp.launch.command.split_first()?;
    if args != program_args
        || Path::new(executable).file_name()? != Path::new(program).file_name()?
        || executable_path(executable).is_none()
    {
        return None;
    }
    Some(
        std::iter::once(executable.clone())
            .chain(acp.auth_args.iter().cloned())
            .collect(),
    )
}

fn enabled_plugins(config_path: &Path) -> Result<Vec<EnabledPlugin>, LaunchError> {
    let cfg = config_loader::load_from(config_path)?;
    let mut owners = BTreeMap::<String, PathBuf>::new();
    let mut out = Vec::new();
    for entry in cfg.plugins {
        if !entry.enabled {
            continue;
        }
        let manifest_path =
            phux_config::plugin::resolve_manifest_path(&entry.manifest, config_path);
        let manifest =
            phux_config::plugin::load_plugin_manifest(&manifest_path).map_err(|source| {
                LaunchError::Manifest {
                    path: manifest_path.clone(),
                    source,
                }
            })?;
        if let Some(first) = owners.insert(manifest.id.clone(), manifest.plugin_root.clone()) {
            return Err(LaunchError::DuplicatePluginId {
                id: manifest.id,
                first,
                second: manifest.plugin_root,
            });
        }
        out.push(EnabledPlugin {
            plugin_id: manifest.id,
            plugin_root: manifest.plugin_root,
        });
    }
    Ok(out)
}

/// A plugin's `integrations/*.toml`, sorted; none when the directory is
/// missing.
fn template_paths(plugin_root: &Path) -> Result<Vec<PathBuf>, LaunchError> {
    let dir = plugin_root.join(INTEGRATIONS_DIR);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(LaunchError::Dir { path: dir, source }),
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .collect();
    paths.sort();
    Ok(paths)
}
