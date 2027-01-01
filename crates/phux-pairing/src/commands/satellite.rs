//! The `[[satellites]]` machine registry behind `phux host --role satellite`.

use std::path::{Path, PathBuf};

use phux_config::loader as config_loader;
use phux_config::{SatelliteConfigEntry, UplinkLink};
use toml_edit::{TableLike, value};

use crate::commands::toml_registry;

/// The `config.toml` key this registry owns.
const KEY: &str = "satellites";

#[derive(Debug, Clone)]
pub struct SatelliteEntry {
    pub(crate) index: usize,
    pub name: String,
    pub(crate) endpoint: String,
    pub enabled: bool,
    /// Path to the pairing-token file. The path is displayable;
    /// the token bytes behind it are the secret and are never read here.
    pub(crate) token_file: Option<PathBuf>,
    /// TLS certificate SHA-256 pin, as printed by `phux pair`. Not a secret.
    pub(crate) cert_fingerprint: Option<String>,
    /// Palette id overriding the hashed colour (`phux host color`).
    pub(crate) color: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct NewSatellite {
    name: String,
    endpoint: String,
    enabled: bool,
    token_file: Option<PathBuf>,
    cert_fingerprint: Option<String>,
    /// Positive full-join marker. Registration writes it; a missing marker
    /// on an older entry grants no share.
    link: Option<UplinkLink>,
}

impl NewSatellite {
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn token_file(&self) -> Option<&Path> {
        self.token_file.as_deref()
    }

    pub(crate) fn cert_fingerprint(&self) -> Option<&str> {
        self.cert_fingerprint.as_deref()
    }

    pub(crate) fn new(
        name: &str,
        endpoint: &str,
        enabled: bool,
        token_file: Option<&Path>,
        cert_fingerprint: Option<&str>,
    ) -> Result<Self, String> {
        Ok(Self {
            name: registry_name(name)?,
            endpoint: registry_endpoint(endpoint)?,
            enabled,
            token_file: token_file.map(registry_token_file).transpose()?,
            cert_fingerprint: cert_fingerprint.map(registry_fingerprint).transpose()?,
            // A satellite this hub registers is a full join. Mail-only and
            // share-only tickets do not call this constructor.
            link: Some(UplinkLink::Full),
        })
    }
}

pub fn load_registry() -> Result<Vec<SatelliteEntry>, String> {
    load_registry_from(&config_loader::config_path())
}

pub(crate) fn load_registry_from(path: &Path) -> Result<Vec<SatelliteEntry>, String> {
    let cfg = config_loader::load_from(path).map_err(|err| err.to_string())?;
    toml_registry::reject_duplicate_names(
        cfg.satellites.iter().map(|s| s.name.as_str()),
        "satellite",
    )?;
    Ok(cfg
        .satellites
        .into_iter()
        .enumerate()
        .map(|(index, satellite)| entry_from_config(index, satellite))
        .collect())
}

/// A mail-only re-ticket of a name that was `link = "full"` drops that marker.
pub(crate) fn clear_full_join_marker_at(path: &Path, name: &str) -> Result<bool, String> {
    let cfg = config_loader::load_from(path).map_err(|err| err.to_string())?;
    let Some(sat) = cfg.satellites.iter().find(|entry| entry.name == name) else {
        return Ok(false);
    };
    if sat.link != Some(UplinkLink::Full) {
        return Ok(false);
    }
    let cleared = NewSatellite {
        name: sat.name.clone(),
        endpoint: sat.endpoint.clone(),
        enabled: sat.enabled,
        token_file: sat.token_file.clone(),
        cert_fingerprint: sat.cert_fingerprint.clone(),
        link: None,
    };
    add_or_update_at(path, &cleared)?;
    Ok(true)
}

pub(crate) fn add_or_update(new: &NewSatellite) -> Result<SatelliteEntry, String> {
    add_or_update_at(&config_loader::config_path(), new)
}

pub(crate) fn add_or_update_at(path: &Path, new: &NewSatellite) -> Result<SatelliteEntry, String> {
    toml_registry::upsert_machine(
        path,
        KEY,
        || {
            Ok(load_registry_from(path)?
                .into_iter()
                .find(|entry| entry.name == new.name)
                .map(|entry| entry.index))
        },
        |table| fill_table(table, new),
    )?;
    // Read back, so the entry carries what the add kept (its colour).
    load_registry_from(path)?
        .into_iter()
        .find(|entry| entry.name == new.name)
        .ok_or_else(|| "satellite disappeared after write".to_owned())
}

pub(crate) fn remove_entry(entry: &SatelliteEntry) -> Result<(), String> {
    remove_entry_at(&config_loader::config_path(), entry)
}

pub(crate) fn remove_entry_at(path: &Path, entry: &SatelliteEntry) -> Result<(), String> {
    toml_registry::remove_machine_entry(path, KEY, &entry.name, &entry.endpoint)
}

/// Name the pair `certificate` and `key` in every entry that names the one of
/// `old`: a hub may present what this machine enrolled as a remote. Returns
/// whether any did.
pub(crate) fn replace_identity_at(
    path: &Path,
    old: &Path,
    certificate: &Path,
    key: &Path,
) -> Result<bool, String> {
    // A link to the file is as good as its name.
    let is_old = |named: &Path| {
        let real = |path: &Path| path.canonicalize().ok();
        named == old || real(named).is_some_and(|named| Some(named) == real(old))
    };
    let mut doc = toml_registry::edit_document(path)?;
    let mut tables = toml_registry::tables_mut(&mut doc, KEY)?;
    let mut is_changed = false;
    for index in 0..tables.len() {
        let Some(table) = tables.get_mut(index) else {
            continue;
        };
        let named = table.get("client-cert").and_then(toml_edit::Item::as_str);
        if named.is_some_and(|named| is_old(Path::new(named))) {
            table.insert("client-cert", value(certificate.display().to_string()));
            table.insert("client-key", value(key.display().to_string()));
            is_changed = true;
        }
    }
    if is_changed {
        doc.commit()?;
    }
    let left = config_loader::load_from(path).map_err(|err| err.to_string())?;
    let mut left = left.satellites.iter();
    let left = left.find(|entry| entry.client_cert.as_deref().is_some_and(is_old));
    left.map_or(Ok(is_changed), |entry| {
        Err(format!("{} is set in another file", entry.name))
    })
}

fn entry_from_config(index: usize, satellite: SatelliteConfigEntry) -> SatelliteEntry {
    SatelliteEntry {
        index,
        name: satellite.name,
        endpoint: satellite.endpoint,
        enabled: satellite.enabled,
        token_file: satellite.token_file,
        cert_fingerprint: satellite.cert_fingerprint,
        color: satellite.color,
    }
}

pub(crate) fn registry_name(name: &str) -> Result<String, String> {
    toml_registry::plain_machine_name(name)
        .map(str::to_owned)
        .ok_or_else(|| {
            "satellite name must be non-empty and must not contain '/' or ':'".to_owned()
        })
}

fn registry_endpoint(endpoint: &str) -> Result<String, String> {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() || !trimmed.contains("://") {
        Err("satellite endpoint must be a URI such as ssh://devbox".to_owned())
    } else {
        Ok(trimmed.to_owned())
    }
}

/// The token file is later read by the hub daemon, not where
/// `phux host add --role satellite` ran, so it must be absolute.
fn registry_token_file(path: &Path) -> Result<PathBuf, String> {
    toml_registry::validate_token_file(path, "satellite")
}

/// A certificate pin is SHA-256 output: exactly 64 hex digits once the
/// `AB:CD:...` separators `phux pair` prints are dropped. Validating here
/// catches a truncated copy-paste at registration time instead of as a
/// baffling handshake failure when the dialer uses the pin.
fn registry_fingerprint(fingerprint: &str) -> Result<String, String> {
    toml_registry::validate_fingerprint(fingerprint, "satellite")
}

/// Write the whole entry. `add` replaces it, so an absent ADR-0038 auth flag
/// removes the key rather than keeping stale auth material for a new endpoint.
fn fill_table(table: &mut dyn TableLike, new: &NewSatellite) {
    table.insert("name", value(&new.name));
    table.insert("endpoint", value(&new.endpoint));
    table.insert("enabled", value(new.enabled));
    let token_file = new
        .token_file
        .as_ref()
        .map(|path| path.display().to_string());
    toml_registry::set_or_remove(table, "token-file", token_file);
    toml_registry::set_or_remove(table, "cert-fingerprint", new.cert_fingerprint.as_ref());
    toml_registry::set_or_remove(table, "link", new.link.map(|link| link.as_str().to_owned()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mail_only_reticket_clears_a_full_marker() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "[[satellites]]\nname = \"box\"\nendpoint = \"ssh://box\"\nlink = \"full\"\n",
        )
        .unwrap();
        assert!(clear_full_join_marker_at(&path, "box").unwrap());
        let cfg = config_loader::load_from(&path).unwrap();
        assert_eq!(cfg.satellites[0].link, None);
        assert!(!clear_full_join_marker_at(&path, "box").unwrap());
    }
}
