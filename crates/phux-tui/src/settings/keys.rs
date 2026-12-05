//! Resolver construction and readable binding diagnostics.
use phux_config::{
    KeybindingsCfg,
    keybind::{BindingDiagnostic, Resolver},
};

/// Merge the accepted native tables; user bindings/unbindings win defaults.
pub(super) fn merged_keybindings(
    cfg: &phux_config::Config,
    plugin_actions: &[phux_config::plugin::actions::PluginActionEntry],
    lua: Option<&phux_lua::worker::Loaded>,
    catalog: &phux_plugin::catalog::CatalogSnapshot,
    configured_unbound: &std::collections::BTreeSet<phux_config::keybind::KeyChord>,
) -> KeybindingsCfg {
    let mut kb = cfg.keybindings.clone();
    phux_config::plugin::actions::merge_plugin_bindings(&mut kb, plugin_actions);
    if let Some(lua) = lua {
        crate::lua::merge_bindings(&mut kb, lua);
    }
    let unbound = crate::attach::plugin_catalog::global_unbindings(configured_unbound, lua);
    crate::attach::plugin_catalog::merge_shortcuts(&mut kb, catalog, &unbound);
    for problem in crate::render::overlay::copy_mode::set_copy_mode_keys(&kb.modes) {
        tracing::warn!("{problem}");
    }
    kb
}

/// A bad chord disables only itself; reload remains strict.
pub(crate) fn build_resolver_from(kb: &KeybindingsCfg) -> (Resolver, Vec<BindingDiagnostic>) {
    let (resolver, diagnostics) = Resolver::new_lenient(kb);
    for diag in &diagnostics {
        tracing::warn!(binding = %diag.binding, error = %diag.error, "keybinding disabled");
    }
    (resolver, diagnostics)
}

pub(crate) fn keybind_error_line(diags: &[BindingDiagnostic]) -> String {
    let Some(first) = diags.first() else {
        return String::new();
    };
    let more = diags.len() - 1;
    if more == 0 {
        format!(
            "keybinding \"{}\" disabled: {} (run: phux config check)",
            first.binding, first.error
        )
    } else {
        format!(
            "keybinding \"{}\" disabled: {} (+{more} more; run: phux config check)",
            first.binding, first.error
        )
    }
}
