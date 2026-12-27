//! Does every plugin that the config names load, and is its package still the
//! one that was installed?

use phux_plugin::catalog::CatalogSnapshot;
use phux_plugin::health::project_health;

use super::{Check, count};
use crate::commands::plugin::{PackageEvidence, observe_packages};

const NAME: &str = "plugins";

pub(super) fn check_plugins() -> Check {
    let config = phux_config::loader::config_path();
    let source = match CatalogSnapshot::load(&config, 0) {
        Ok(source) => source,
        Err(why) => return Check::fail(NAME, why.to_string(), "run `phux config check`"),
    };
    let packages = observe_packages(&source);
    let owner = packages.as_ref().ok().map(PackageEvidence::as_observation);
    let broken = match project_health(&source, owner.as_ref(), None, None) {
        Ok(report) => report.errors,
        Err(why) => vec![why.to_string()],
    };
    if !broken.is_empty() {
        let hint =
            "`phux plugin list` names each one; `phux plugin update` installs a package anew";
        return Check::fail(NAME, broken.join("; "), hint);
    }
    let unknown = packages.map_or_else(|why| vec![why], |seen| seen.diagnostics);
    if !unknown.is_empty() {
        let hint = "run `phux doctor` again when no `phux plugin` command runs";
        return Check::warn(NAME, unknown.join("; "), hint);
    }
    Check::pass(NAME, count(source.rows.len(), "plugin", "plugins"))
}
