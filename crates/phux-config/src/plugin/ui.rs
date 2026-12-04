//! `[ui]`: the in-app UI table. Validated here so `phux plugin validate`
//! and every client read one meaning: an entry module that is a regular
//! `.js` file under the plugin root, a contract whose major this phux
//! implements, and capabilities it knows.

use std::path::{Component, Path};

use super::{PluginManifestError, PluginManifestUi, UI_CAPABILITIES, UI_CONTRACT};

/// `MAJOR.MINOR` as two numbers; `None` for anything else.
#[must_use]
pub fn parse_ui_contract(contract: &str) -> Option<(u32, u32)> {
    let (major, minor) = contract.trim().split_once('.')?;
    let number = |part: &str| {
        (!part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
            .then(|| part.parse().ok())
            .flatten()
    };
    Some((number(major)?, number(minor)?))
}

/// Whether `contract` is newer than this phux's [`UI_CONTRACT`] within the
/// same major: it loads, and what the newer minor adds is absent.
#[must_use]
pub fn ui_contract_is_newer(contract: &str) -> bool {
    match (parse_ui_contract(contract), parse_ui_contract(UI_CONTRACT)) {
        (Some((major, minor)), Some((ours, our_minor))) => major == ours && minor > our_minor,
        _ => false,
    }
}

const fn invalid(message: String) -> PluginManifestError {
    PluginManifestError::Invalid(message)
}

pub(super) fn normalize_ui(
    entry: &str,
    contract: &str,
    capabilities: &[String],
    plugin_root: &Path,
) -> Result<PluginManifestUi, PluginManifestError> {
    let entry = entry.trim().to_owned();
    check_entry(&entry, plugin_root)?;
    let contract = contract.trim().to_owned();
    let Some((major, _)) = parse_ui_contract(&contract) else {
        return Err(invalid(format!(
            "plugin [ui] contract {} must be MAJOR.MINOR, such as {UI_CONTRACT}",
            phux_protocol::text::quoted(&contract)
        )));
    };
    let ours = parse_ui_contract(UI_CONTRACT).map_or(0, |(major, _)| major);
    if major != ours {
        return Err(invalid(format!(
            "plugin [ui] contract {contract} is not supported: this phux implements {UI_CONTRACT}"
        )));
    }
    for capability in capabilities {
        if !UI_CAPABILITIES.contains(&capability.as_str()) {
            return Err(invalid(format!(
                "plugin [ui] capability {capability:?} is unknown (known: {})",
                UI_CAPABILITIES.join(", ")
            )));
        }
    }
    super::validate::reject_duplicate_ids(
        capabilities.iter().map(String::as_str),
        "plugin [ui] capability",
    )?;
    let capabilities = UI_CAPABILITIES
        .iter()
        .filter(|known| capabilities.iter().any(|asked| asked == *known))
        .map(|known| (*known).to_owned())
        .collect();
    Ok(PluginManifestUi {
        entry,
        contract,
        capabilities,
    })
}

/// The entry is a relative, `/`-separated path to a `.js` file under the
/// root, every step of it a real directory or file: a symlink is refused,
/// as the client's loader skips one.
fn check_entry(entry: &str, plugin_root: &Path) -> Result<(), PluginManifestError> {
    let path = Path::new(entry);
    let plain = !entry.is_empty()
        && !entry.contains('\\')
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
        && entry.split('/').all(|part| !part.is_empty());
    if !plain {
        return Err(invalid(format!(
            "plugin [ui] entry {} must be a relative path under the plugin root",
            phux_protocol::text::quoted(entry)
        )));
    }
    if path.extension().and_then(|ext| ext.to_str()) != Some("js") {
        return Err(invalid(format!(
            "plugin [ui] entry {} must be a .js file",
            phux_protocol::text::quoted(entry)
        )));
    }
    let mut at = plugin_root.to_path_buf();
    let steps: Vec<_> = path.components().collect();
    for (index, step) in steps.iter().enumerate() {
        at.push(step);
        let last = index + 1 == steps.len();
        let kind = std::fs::symlink_metadata(&at).map(|meta| meta.file_type());
        let fits = match &kind {
            Ok(kind) if last => kind.is_file(),
            Ok(kind) => kind.is_dir(),
            Err(_) => false,
        };
        if !fits {
            let why = match kind {
                Ok(kind) if kind.is_symlink() => "is a symlink",
                Ok(_) if last => "is not a regular file",
                Ok(_) => "is not a directory",
                Err(_) => "does not exist",
            };
            return Err(invalid(format!(
                "plugin [ui] entry {}: {} {why}",
                phux_protocol::text::quoted(entry),
                at.display()
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(files: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("a temp dir");
        for file in files {
            let path = dir.path().join(file);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("dirs");
            std::fs::write(path, "module.exports = {};").expect("a file");
        }
        dir
    }

    fn ui(
        entry: &str,
        contract: &str,
        capabilities: &[&str],
        at: &Path,
    ) -> Result<PluginManifestUi, String> {
        normalize_ui(
            entry,
            contract,
            &capabilities
                .iter()
                .map(|c| (*c).to_owned())
                .collect::<Vec<_>>(),
            at,
        )
        .map_err(|error| error.to_string())
    }

    #[test]
    fn a_good_table_normalizes_its_capabilities_into_known_order() {
        let dir = root(&["ui.js", "lib/fmt.js"]);
        let table =
            ui("ui.js", " 0.1 ", &["actions.run", "panes.read"], dir.path()).expect("a valid [ui]");
        assert_eq!(table.contract, "0.1");
        assert_eq!(table.capabilities, ["panes.read", "actions.run"]);
        assert!(ui("lib/fmt.js", "0.1", &[], dir.path()).is_ok());
    }

    #[test]
    fn a_bad_contract_is_refused_and_a_newer_minor_loads() {
        let dir = root(&["ui.js"]);
        for bad in ["1", "0.1.0", "v0.1", "", "0.x"] {
            let error = ui("ui.js", bad, &[], dir.path()).expect_err(bad);
            assert!(error.contains("MAJOR.MINOR"), "{bad}: {error}");
        }
        let error = ui("ui.js", "1.0", &[], dir.path()).expect_err("another major");
        assert!(error.contains("not supported"), "{error}");
        assert!(ui("ui.js", "0.9", &[], dir.path()).is_ok());
        assert!(ui_contract_is_newer("0.9"));
        assert!(!ui_contract_is_newer(UI_CONTRACT));
        assert!(!ui_contract_is_newer("1.0"));
    }

    #[test]
    fn an_unknown_or_repeated_capability_is_refused() {
        let dir = root(&["ui.js"]);
        let error = ui("ui.js", "0.1", &["fs.read"], dir.path()).expect_err("unknown");
        assert!(error.contains("\"fs.read\" is unknown"), "{error}");
        let error =
            ui("ui.js", "0.1", &["panes.read", "panes.read"], dir.path()).expect_err("repeat");
        assert!(error.contains("duplicate"), "{error}");
    }

    #[test]
    fn the_entry_must_be_a_js_file_inside_the_root() {
        let dir = root(&["ui.js", "notes.txt", "sub/ui.js"]);
        let outside = root(&["evil.js"]);
        for (entry, why) in [
            ("missing.js", "does not exist"),
            ("notes.txt", "must be a .js file"),
            ("../evil.js", "relative path under the plugin root"),
            ("/etc/passwd.js", "relative path under the plugin root"),
            ("./ui.js", "relative path under the plugin root"),
            ("sub//ui.js", "relative path under the plugin root"),
            ("sub", "must be a .js file"),
            ("", "relative path under the plugin root"),
        ] {
            let error = ui(entry, "0.1", &[], dir.path()).expect_err(entry);
            assert!(error.contains(why), "{entry}: {error}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside.path().join("evil.js"), dir.path().join("link.js"))
                .expect("a symlink");
            std::os::unix::fs::symlink(outside.path(), dir.path().join("away"))
                .expect("a symlinked dir");
            let error = ui("link.js", "0.1", &[], dir.path()).expect_err("a symlinked entry");
            assert!(error.contains("is a symlink"), "{error}");
            let error =
                ui("away/evil.js", "0.1", &[], dir.path()).expect_err("through a symlinked dir");
            assert!(error.contains("is a symlink"), "{error}");
        }
    }
}
