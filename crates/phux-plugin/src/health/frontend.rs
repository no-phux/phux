use super::*;
use crate::activation;
use crate::catalog::{CatalogEntry, CatalogRow, Contribution};

pub(super) fn summary(
    configured: &CatalogSnapshot,
    frontend: Option<&FrontendObservation<'_>>,
) -> HealthFact<FrontendHealth> {
    let Some(client) = usable(frontend) else {
        return HealthFact::unknown(
            unavailable("frontend"),
            None,
            "no live in-process frontend observer supplied; another client's activity is unknown",
        );
    };
    HealthFact::known(
        FrontendHealth {
            generation: client.catalog.generation,
            matches_configured_source: activation::same_source(configured, client.catalog),
            rejected: client.rejected.map(bounded),
        },
        source(client),
        Some(client.catalog.generation),
        "actual catalog installed in this calling frontend; retained registrations are reported separately",
    )
}

pub(super) fn observation_errors(frontend: Option<&FrontendObservation<'_>>) -> Vec<String> {
    let Some(client) = usable(frontend) else {
        return Vec::new();
    };
    let mut errors = Vec::new();
    if client.catalog.has_errors() {
        errors.push("calling frontend reports an invalid catalog as installed".into());
    }
    for id in client.active {
        if !client.catalog.entries.iter().any(|entry| entry.id == *id) {
            errors.push(bounded(&format!(
                "{} generation {} has a native registration outside its installed catalog: {id:?}",
                client.adapter, client.catalog.generation
            )));
        }
    }
    for plugin in client.active_ui {
        if !client
            .catalog
            .manifests
            .iter()
            .any(|manifest| manifest.id == *plugin && manifest.ui.is_some())
        {
            errors.push(bounded(&format!(
                "{} generation {} has an undeclared confined UI instance: {plugin}",
                client.adapter, client.catalog.generation
            )));
        }
    }
    errors
}

pub(super) fn populate(
    plugin: &mut PluginHealth,
    row: &CatalogRow,
    configured: &CatalogSnapshot,
    frontend: Option<&FrontendObservation<'_>>,
) {
    let client = usable(frontend);
    if plugin.configured {
        for entry in configured
            .entries
            .iter()
            .filter(|entry| Some(&entry.id.plugin) == row.plugin_id.as_ref())
        {
            plugin.contributions.push(entry_health(entry, client));
        }
        for id in &row.unavailable_contributions {
            plugin
                .contributions
                .push(unavailable_entry(id, row, configured, client));
        }
        plugin.ui = current_ui(row, configured, client);
    }
    append_retained(plugin, row, configured, client);
}

fn usable<'a, 'b>(
    frontend: Option<&'a FrontendObservation<'b>>,
) -> Option<&'a FrontendObservation<'b>> {
    frontend
        .filter(|client| !client.adapter.trim().is_empty() && !client.incarnation.trim().is_empty())
}

fn source(client: &FrontendObservation<'_>) -> HealthSource {
    HealthSource::Frontend {
        adapter: client.adapter.into(),
        incarnation: client.incarnation.into(),
    }
}

fn entry_health(
    entry: &CatalogEntry,
    client: Option<&FrontendObservation<'_>>,
) -> ContributionHealth {
    let Some(client) = client else {
        return ContributionHealth {
            id: entry.id.clone(),
            plugin_root: entry.plugin_root.clone(),
            unsupported_capabilities: Vec::new(),
            supported: HealthFact::unknown(
                unavailable("frontend"),
                None,
                "native support unknown without this client's observer",
            ),
            activation: HealthFact::unknown(
                unavailable("frontend"),
                None,
                "native registration unknown; manifest validity is not activation",
            ),
        };
    };
    let overrides: Vec<_> = client
        .overrides
        .iter()
        .filter(|fact| fact.id == entry.id)
        .take(2)
        .collect();
    let missing = missing_capabilities(entry, client);
    let (support, reason) = entry_support(entry, client, &overrides, &missing);
    ContributionHealth {
        id: entry.id.clone(),
        plugin_root: entry.plugin_root.clone(),
        activation: entry_activation(
            entry,
            client,
            support,
            overrides.first().copied(),
            overrides.len() > 1,
        ),
        supported: support.map_or_else(
            || HealthFact::unknown(source(client), Some(client.catalog.generation), &reason),
            |support| {
                HealthFact::known(
                    support,
                    source(client),
                    Some(client.catalog.generation),
                    &reason,
                )
            },
        ),
        unsupported_capabilities: missing,
    }
}

fn missing_capabilities(entry: &CatalogEntry, client: &FrontendObservation<'_>) -> Vec<Capability> {
    let Contribution::Action(action) = &entry.contribution else {
        return Vec::new();
    };
    action
        .capabilities
        .iter()
        .filter(|capability| !client.capabilities.contains(capability))
        .copied()
        .collect()
}

fn entry_support(
    entry: &CatalogEntry,
    client: &FrontendObservation<'_>,
    overrides: &[&ContributionOverride],
    missing: &[Capability],
) -> (Option<ContributionSupport>, String) {
    if overrides.len() > 1 {
        return (
            None,
            "ambiguous frontend support observations for this typed identity".into(),
        );
    }
    let (mut support, mut reason) = if let Some(fact) = overrides.first() {
        if fact.reason.trim().is_empty() {
            return (
                None,
                "frontend per-entry support observation lacks a precise reason".into(),
            );
        }
        (fact.support, fact.reason.clone())
    } else if client.supported_kinds.contains(&entry.id.kind) {
        (
            ContributionSupport::Supported,
            format!(
                "{} implements {:?} contributions",
                client.adapter, entry.id.kind
            ),
        )
    } else {
        (
            ContributionSupport::Unsupported,
            format!(
                "{} does not implement {:?} contributions",
                client.adapter, entry.id.kind
            ),
        )
    };
    if support == ContributionSupport::Supported && !missing.is_empty() {
        support = ContributionSupport::Partial;
        reason = format!("{reason}; unsupported declared effect capabilities: {missing:?}");
    }
    (Some(support), reason)
}

fn entry_activation(
    entry: &CatalogEntry,
    client: &FrontendObservation<'_>,
    support: Option<ContributionSupport>,
    fact: Option<&ContributionOverride>,
    ambiguous: bool,
) -> HealthFact<ContributionState> {
    let evidence = source(client);
    let generation = Some(client.catalog.generation);
    if ambiguous {
        return HealthFact::unknown(evidence, generation, "ambiguous native observations");
    }
    if !client.catalog.entries.contains(entry) {
        return HealthFact::known(
            ContributionState::Inactive,
            evidence,
            generation,
            "this exact declaration/root is not in the calling frontend's installed catalog; retained declarations are separate",
        );
    }
    let registered = client.active.contains(&entry.id);
    if registered && (support.is_none() || support == Some(ContributionSupport::Unsupported)) {
        return HealthFact::unknown(
            evidence,
            generation,
            "frontend support and registration facts are contradictory or incomplete",
        );
    }
    if let Some(state) = fact.and_then(|fact| fact.state) {
        return exception_activation(
            state,
            registered,
            fact.map_or("native owner exception", |fact| fact.reason.as_str()),
            evidence,
            generation,
        );
    }
    let state = if registered {
        ContributionState::Active
    } else {
        ContributionState::Inactive
    };
    HealthFact::known(
        state,
        evidence,
        generation,
        if registered {
            "actually registered in this calling frontend; not proof of a running child"
        } else {
            "not present in this calling frontend's complete native registration set"
        },
    )
}

fn exception_activation(
    state: ContributionState,
    registered: bool,
    reason: &str,
    evidence: HealthSource,
    generation: Option<u64>,
) -> HealthFact<ContributionState> {
    if state == ContributionState::Active && !registered
        || state == ContributionState::Inactive && registered
    {
        return HealthFact::unknown(
            evidence,
            generation,
            "frontend registration and per-entry exception contradict one another",
        );
    }
    let reason = if reason.trim().is_empty() {
        "native owner reported this state without a diagnostic"
    } else {
        reason
    };
    HealthFact::known(state, evidence, generation, reason)
}

fn unavailable_entry(
    id: &ContributionId,
    row: &CatalogRow,
    configured: &CatalogSnapshot,
    client: Option<&FrontendObservation<'_>>,
) -> ContributionHealth {
    let reason = exclusion_reason(id, row);
    let root = configured
        .manifests
        .iter()
        .find(|manifest| manifest.id == id.plugin)
        .map_or_else(PathBuf::new, |manifest| manifest.plugin_root.clone());
    ContributionHealth {
        id: id.clone(),
        plugin_root: root,
        unsupported_capabilities: Vec::new(),
        supported: HealthFact::known(
            ContributionSupport::Unsupported,
            HealthSource::Catalog,
            Some(configured.generation),
            &reason,
        ),
        activation: unavailable_activation(id, configured, client),
    }
}

fn unavailable_activation(
    id: &ContributionId,
    configured: &CatalogSnapshot,
    client: Option<&FrontendObservation<'_>>,
) -> HealthFact<ContributionState> {
    let Some(client) = client else {
        return HealthFact::unknown(
            unavailable("frontend"),
            None,
            "catalog exclusion does not prove another frontend retired an older registration",
        );
    };
    if !activation::same_source(configured, client.catalog) || client.active.contains(id) {
        return HealthFact::unknown(
            source(client),
            Some(client.catalog.generation),
            "excluded current declaration has no matching native observation; actual retained registrations are separate",
        );
    }
    HealthFact::known(
        ContributionState::Inactive,
        source(client),
        Some(client.catalog.generation),
        "excluded declaration absent from this caller's complete native registration set",
    )
}

fn exclusion_reason(id: &ContributionId, row: &CatalogRow) -> String {
    let prefix = if id.kind == ContributionKind::Profile {
        "profile".into()
    } else {
        format!("{:?}", id.kind)
    };
    let label = format!("{prefix} {:?}", id.local);
    row.diagnostics
        .iter()
        .find(|reason| reason.starts_with(&label))
        .map_or_else(
            || format!("{label} excluded by shared platform/dependency projection"),
            Clone::clone,
        )
}

fn append_retained(
    plugin: &mut PluginHealth,
    row: &CatalogRow,
    configured: &CatalogSnapshot,
    client: Option<&FrontendObservation<'_>>,
) {
    let Some(client) = client else {
        return;
    };
    let Some(installed_row) = client
        .catalog
        .rows
        .iter()
        .find(|installed| installed.manifest_path == row.manifest_path)
    else {
        return;
    };
    if let Some(manifest) = client
        .catalog
        .manifests
        .iter()
        .find(|manifest| Some(&manifest.id) == installed_row.plugin_id.as_ref())
    {
        plugin.frontend_version = HealthFact::known(
            manifest.version.clone(),
            source(client),
            Some(client.catalog.generation),
            "manifest version in this calling frontend's actual installed catalog",
        );
    }
    for entry in client
        .catalog
        .entries
        .iter()
        .filter(|entry| Some(&entry.id.plugin) == installed_row.plugin_id.as_ref())
    {
        if plugin.configured && configured.entries.contains(entry) {
            continue;
        }
        plugin
            .retained_contributions
            .push(entry_health(entry, Some(client)));
    }
    let old_ui = current_ui(installed_row, client.catalog, Some(client));
    for ui in old_ui {
        if plugin.ui.iter().any(|current| {
            current.plugin_id == ui.plugin_id
                && current.plugin_root == ui.plugin_root
                && current.contract == ui.contract
        }) && ui_declaration_equal(installed_row, configured, client.catalog)
        {
            continue;
        }
        plugin.retained_ui.push(ui);
    }
}

fn ui_declaration_equal(
    row: &CatalogRow,
    configured: &CatalogSnapshot,
    installed: &CatalogSnapshot,
) -> bool {
    let current = configured
        .manifests
        .iter()
        .find(|manifest| Some(&manifest.id) == row.plugin_id.as_ref())
        .and_then(|manifest| manifest.ui.as_ref());
    let actual = installed
        .manifests
        .iter()
        .find(|manifest| Some(&manifest.id) == row.plugin_id.as_ref())
        .and_then(|manifest| manifest.ui.as_ref());
    current == actual
}

fn current_ui(
    row: &CatalogRow,
    catalog: &CatalogSnapshot,
    client: Option<&FrontendObservation<'_>>,
) -> Vec<UiHealth> {
    let Some(manifest) = catalog
        .manifests
        .iter()
        .find(|manifest| Some(&manifest.id) == row.plugin_id.as_ref())
    else {
        return Vec::new();
    };
    let Some(ui) = &manifest.ui else {
        return Vec::new();
    };
    let (supported, activation) = ui_facts(manifest, client);
    vec![UiHealth {
        plugin_id: manifest.id.clone(),
        plugin_root: manifest.plugin_root.clone(),
        contract: ui.contract.clone(),
        supported,
        activation,
    }]
}

fn ui_facts(
    manifest: &phux_config::plugin::PluginManifest,
    client: Option<&FrontendObservation<'_>>,
) -> (
    HealthFact<ContributionSupport>,
    HealthFact<ContributionState>,
) {
    let Some(client) = client else {
        return (
            HealthFact::unknown(
                unavailable("frontend"),
                None,
                "confined script-tier support unknown without a frontend observer",
            ),
            HealthFact::unknown(
                unavailable("frontend"),
                None,
                "script instance registration unknown",
            ),
        );
    };
    let overrides: Vec<_> = client
        .ui_overrides
        .iter()
        .filter(|fact| fact.plugin_id == manifest.id)
        .take(2)
        .collect();
    let (support, reason) = script_support(client, &overrides);
    let supported = support.map_or_else(
        || HealthFact::unknown(source(client), Some(client.catalog.generation), &reason),
        |support| {
            HealthFact::known(
                support,
                source(client),
                Some(client.catalog.generation),
                &reason,
            )
        },
    );
    let active = ui_activation(
        manifest,
        client,
        support,
        overrides.first().copied(),
        overrides.len() > 1,
    );
    (supported, active)
}

fn script_support(
    client: &FrontendObservation<'_>,
    overrides: &[&UiOverride],
) -> (Option<ContributionSupport>, String) {
    if overrides.len() > 1 {
        return (None, "ambiguous per-plugin script observations".into());
    }
    if let Some(fact) = overrides.first() {
        if fact.reason.trim().is_empty() {
            return (
                None,
                "script support observation lacks a precise reason".into(),
            );
        }
        return (Some(fact.support), fact.reason.clone());
    }
    if client.ui.reason.trim().is_empty() {
        return (
            None,
            "calling frontend supplied no confined script support reason".into(),
        );
    }
    let support = if client.ui.supported {
        ContributionSupport::Supported
    } else {
        ContributionSupport::Unsupported
    };
    (Some(support), client.ui.reason.clone())
}

fn ui_installed(
    manifest: &phux_config::plugin::PluginManifest,
    client: &FrontendObservation<'_>,
) -> bool {
    client.catalog.manifests.iter().any(|actual| {
        actual.id == manifest.id
            && actual.plugin_root == manifest.plugin_root
            && actual.ui == manifest.ui
    })
}

fn ui_activation(
    manifest: &phux_config::plugin::PluginManifest,
    client: &FrontendObservation<'_>,
    support: Option<ContributionSupport>,
    fact: Option<&UiOverride>,
    ambiguous: bool,
) -> HealthFact<ContributionState> {
    let evidence = source(client);
    let generation = Some(client.catalog.generation);
    if ambiguous {
        return HealthFact::unknown(
            evidence,
            generation,
            "ambiguous script instance observations",
        );
    }
    let installed = ui_installed(manifest, client);
    if !installed {
        return HealthFact::known(
            ContributionState::Inactive,
            evidence,
            generation,
            "this exact script declaration is not in the calling frontend's installed catalog",
        );
    }
    let registered = client.active_ui.contains(&manifest.id);
    if registered && (support.is_none() || support == Some(ContributionSupport::Unsupported)) {
        return HealthFact::unknown(
            evidence,
            generation,
            "frontend script support and registration facts are contradictory or incomplete",
        );
    }
    if let Some(state) = fact.and_then(|fact| fact.state) {
        return exception_activation(
            state,
            registered,
            fact.map_or("script owner exception", |fact| fact.reason.as_str()),
            evidence,
            generation,
        );
    }
    let state = if registered {
        ContributionState::Active
    } else {
        ContributionState::Inactive
    };
    HealthFact::known(
        state,
        evidence,
        generation,
        if registered {
            "confined script tier actually instantiated in this calling frontend"
        } else {
            "this exact script declaration is not instantiated in the calling frontend"
        },
    )
}
