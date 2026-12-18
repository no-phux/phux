//! The computers this phone has paired with: what the iOS host keeps in
//! `HostSettings` (`clients/rune/ios/Sources/ConnectionForm.swift`).
//!
//! Each computer's public values (endpoint, pins, relay route, the device
//! key's public tag, its name) are one JSON file in the app's private data
//! directory. Its secrets, the pairing token and the issued certificate
//! chain, and its device key are in the credential store
//! ([`Credentials::system`]), never in the file. Computers are listed most
//! recently paired first; the one last opened is remembered and opens at
//! the next launch.
//!
//! Every call blocks on the file system or the credential store.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rune::credentials::Credentials;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::identity::{DeviceKey, Keys, hex};
use crate::mobile::{Configuration, DeviceSigner};

/// The credential service a computer's secrets are kept under, by a digest
/// of its endpoint: an endpoint is free text, a service name is not.
const SECRET_SERVICE: &str = "sh.phux.rune.handset.computer.";
const SECRET_ACCOUNT: &str = "pairing";
const FILE_NAME: &str = "computers.json";
const VERSION: u32 = 1;

/// A paired computer as the file keeps it: public values only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Computer {
    pub(crate) endpoint: String,
    /// What pairing called it, when it said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    certificate_pin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    authority_ca: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tls_server_name: Option<String>,
    /// The public tag of the device key this computer issued its chain to.
    pub(crate) key_id: String,
}

impl Computer {
    /// What a person calls it: its name, else its host.
    pub(crate) fn label(&self) -> String {
        self.name
            .clone()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| self.host())
    }

    /// The host alone, without a scheme, port or relay route.
    pub(crate) fn host(&self) -> String {
        host_of(&self.endpoint)
    }
}

/// The host of `endpoint`, or the endpoint whole when it has none.
pub(crate) fn host_of(endpoint: &str) -> String {
    url::Url::parse(endpoint)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| endpoint.to_owned())
}

/// What only the credential store keeps for a computer.
#[derive(Serialize, Deserialize)]
struct Secrets {
    #[serde(default)]
    token: Option<String>,
    chain_pem: String,
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    version: u32,
    computers: Vec<Computer>,
    /// The endpoint opened last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last: Option<String>,
}

/// A finished enrollment before it is saved: the pairing's configuration, the
/// chain the computer issued and the key it was issued to.
pub(crate) struct Issued {
    /// The invite's configuration: endpoint, pins, route and token.
    pub(crate) configuration: Value,
    pub(crate) chain_pem: String,
    pub(crate) key: Arc<DeviceKey>,
}

impl std::fmt::Debug for Issued {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Issued")
            .field("endpoint", &self.configuration.get("endpoint"))
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

/// A saved computer ready to dial: its whole configuration, secrets
/// included, and the signer for its device key.
pub(crate) struct Opened {
    pub(crate) computer: Computer,
    pub(crate) configuration: Value,
    pub(crate) signer: Arc<dyn DeviceSigner>,
}

impl std::fmt::Debug for Opened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Opened")
            .field("computer", &self.computer)
            .finish_non_exhaustive()
    }
}

/// The saved computers: one file and the credential store.
#[derive(Clone, Debug)]
pub(crate) struct Store {
    path: Option<PathBuf>,
    credentials: Credentials,
    keys: Keys,
}

impl Store {
    /// The app's store: the file in the app's private data directory and
    /// the platform's credential store.
    pub(crate) fn system() -> Self {
        Self::at(
            data_dir().map(|dir| dir.join(FILE_NAME)),
            Credentials::system(),
        )
    }

    /// A store at `path` (none: nothing persists) over `credentials`.
    pub(crate) fn at(path: Option<PathBuf>, credentials: Credentials) -> Self {
        Self {
            path,
            keys: Keys::new(credentials.clone()),
            credentials,
        }
    }

    /// Every paired computer, most recently paired first. An unreadable
    /// file lists none; pairing again writes a fresh one.
    pub(crate) fn computers(&self) -> Vec<Computer> {
        self.read().computers
    }

    /// The computer opened last, when it is still paired.
    pub(crate) fn last(&self) -> Option<Computer> {
        let file = self.read();
        let last = file.last?;
        file.computers.into_iter().find(|c| c.endpoint == last)
    }

    /// Keep a finished enrollment under `name`, replacing any earlier
    /// pairing with the same endpoint, and make it the one opened last.
    /// The chain is proven to parse and to belong with the key before
    /// anything is written.
    pub(crate) fn save(&self, issued: &Issued, name: Option<&str>) -> Result<Computer, String> {
        let computer = computer_of(issued, name)?;
        let token = issued.configuration["token"].as_str().map(str::to_owned);
        let full = configuration(&computer, token.as_deref(), &issued.chain_pem, false);
        let parsed: Configuration =
            serde_json::from_value(full).map_err(|_| "The pairing is incomplete.".to_owned())?;
        let signer: Arc<dyn DeviceSigner> = issued.key.clone();
        parsed.target_with_identity(Some(signer))?;
        self.keys.save(&issued.key)?;
        let secrets = Secrets {
            token,
            chain_pem: issued.chain_pem.clone(),
        };
        let bytes = serde_json::to_vec(&secrets).map_err(|_| "The pairing is incomplete.")?;
        self.credentials
            .write(&secret_service(&computer.endpoint), SECRET_ACCOUNT, &bytes)
            .map_err(|_| "Could not save the pairing in this phone's key store.".to_owned())?;
        let mut file = self.read();
        let replaced = file
            .computers
            .iter()
            .position(|c| c.endpoint == computer.endpoint)
            .map(|at| file.computers.remove(at));
        file.computers.insert(0, computer.clone());
        file.last = Some(computer.endpoint.clone());
        self.write(&file)?;
        // The computer's earlier key, unless another computer still uses it.
        if let Some(old) = replaced.filter(|old| old.key_id != computer.key_id) {
            self.discard_unshared(&old.key_id, &file);
        }
        Ok(computer)
    }

    /// Open the saved computer at `endpoint`: its secrets and its key, the
    /// configuration the Desk dials, and it becomes the one opened last.
    /// `resume` reopens its remembered session rather than asking afresh.
    pub(crate) fn open(&self, endpoint: &str, resume: bool) -> Result<Opened, String> {
        let mut file = self.read();
        let computer = file
            .computers
            .iter()
            .find(|c| c.endpoint == endpoint)
            .cloned()
            .ok_or("That computer is no longer paired with this phone.")?;
        let stored = self
            .credentials
            .read(&secret_service(endpoint))
            .map_err(|_| "Could not read the pairing from this phone's key store.".to_owned())?
            .ok_or("This phone no longer holds the pairing for that computer. Pair it again.")?;
        let secrets: Secrets = serde_json::from_slice(stored.secret())
            .map_err(|_| "The saved pairing is unreadable. Pair this computer again.".to_owned())?;
        let signer = self.keys.load(&computer.key_id)?;
        let configuration = configuration(
            &computer,
            secrets.token.as_deref(),
            &secrets.chain_pem,
            resume,
        );
        if file.last.as_deref() != Some(endpoint) {
            file.last = Some(endpoint.to_owned());
            // Only which one opens next launch; a failed write changes nothing now.
            let _ = self.write(&file);
        }
        Ok(Opened {
            computer,
            configuration,
            signer,
        })
    }

    /// Forget the computer at `endpoint`: its record, its secrets and,
    /// unless another computer shares it, its device key.
    pub(crate) fn forget(&self, endpoint: &str) -> Result<(), String> {
        let mut file = self.read();
        let Some(at) = file.computers.iter().position(|c| c.endpoint == endpoint) else {
            return Ok(());
        };
        let gone = file.computers.remove(at);
        if file.last.as_deref() == Some(endpoint) {
            file.last = None;
        }
        self.write(&file)?;
        self.discard_unshared(&gone.key_id, &file);
        self.credentials
            .delete(&secret_service(endpoint))
            .map(|_| ())
            .map_err(|_| "Could not remove the computer's pairing from this phone.".to_owned())
    }

    /// Remove a staged key nothing was saved with.
    pub(crate) fn discard(&self, key: &DeviceKey) {
        let _ = self.keys.discard(&key.key_id());
    }

    fn discard_unshared(&self, key_id: &str, file: &File) {
        if !file.computers.iter().any(|c| c.key_id == key_id) {
            // A key the store kept costs nothing but space; its computer is gone.
            let _ = self.keys.discard(key_id);
        }
    }

    fn read(&self) -> File {
        let Some(path) = &self.path else {
            return File::default();
        };
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<File>(&bytes).ok())
            .filter(|file| file.version == VERSION)
            .unwrap_or_default()
    }

    fn write(&self, file: &File) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let stamped = File {
            version: VERSION,
            computers: file.computers.clone(),
            last: file.last.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&stamped).map_err(|_| "Could not save.")?;
        replace(path, &bytes).map_err(|_| "Could not save this phone's computers.".to_owned())
    }
}

/// Write `bytes` to `path` whole or not at all.
fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let staged = path.with_extension("json.new");
    std::fs::write(&staged, bytes)?;
    std::fs::rename(&staged, path)
}

fn secret_service(endpoint: &str) -> String {
    let digest = hex(&Sha256::digest(endpoint.as_bytes())[..16]);
    format!("{SECRET_SERVICE}{digest}")
}

/// The public record of `issued`, named `name` when pairing gave one.
fn computer_of(issued: &Issued, name: Option<&str>) -> Result<Computer, String> {
    let field = |key: &str| issued.configuration[key].as_str().map(str::to_owned);
    let endpoint = field("endpoint").ok_or("The computer's address is missing.")?;
    if issued.chain_pem.trim().is_empty() {
        return Err("Enrollment returned no certificate chain.".to_owned());
    }
    let name = name
        .map(str::trim)
        .filter(|name| !name.is_empty() && !name.chars().any(char::is_control))
        .map(|name| name.chars().take(128).collect());
    Ok(Computer {
        endpoint,
        name,
        certificate_pin: field("certificate_pin"),
        authority_ca: field("authority_ca"),
        tls_server_name: field("tls_server_name"),
        key_id: issued.key.key_id(),
    })
}

/// The configuration the Desk dials `computer` with (`mobile::Configuration`).
fn configuration(computer: &Computer, token: Option<&str>, chain_pem: &str, resume: bool) -> Value {
    let mut value = json!({
        "endpoint": computer.endpoint,
        "chain_pem": chain_pem,
        "key_id": computer.key_id,
        "resume": resume,
    });
    let mut set = |key: &str, field: Option<&str>| {
        if let Some(field) = field {
            value[key] = json!(field);
        }
    };
    set("token", token);
    set("certificate_pin", computer.certificate_pin.as_deref());
    set("authority_ca", computer.authority_ca.as_deref());
    set("tls_server_name", computer.tls_server_name.as_deref());
    set("name", Some(banner_name(&computer.label())).as_deref());
    value
}

/// What banners call a computer: a host name by its first label, other
/// words whole (as the iOS host does).
fn banner_name(name: &str) -> String {
    let hostname = name.chars().any(char::is_alphabetic) && !name.contains(' ');
    if hostname {
        name.split('.').next().unwrap_or(name).to_owned()
    } else {
        name.to_owned()
    }
}

/// The app's private data directory: `filesDir` on Android, phux's data
/// root elsewhere.
fn data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    {
        rune::android::files_dir().map(|dir| dir.join("handset"))
    }
    #[cfg(not(target_os = "android"))]
    {
        phux_config::data_root().map(|dir| dir.join("handset"))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const CHAIN: &str =
        "-----BEGIN CERTIFICATE-----\nMIIBszCCAVmgAwIBAgIUQ2hhaW4=\n-----END CERTIFICATE-----\n";

    pub(crate) fn token() -> String {
        "ef".repeat(32)
    }

    pub(crate) fn invite_configuration(host: &str) -> Value {
        json!({
            "endpoint": format!("quic://{host}:8788"),
            "certificate_pin": "ab".repeat(32),
            "authority_ca": format!("sha256:{}", "cd".repeat(32)),
            "token": token(),
        })
    }

    pub(crate) fn issued(host: &str) -> Issued {
        Issued {
            configuration: invite_configuration(host),
            chain_pem: CHAIN.to_owned(),
            key: Arc::new(DeviceKey::generate().unwrap()),
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "phux-handset-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join(FILE_NAME)
    }

    #[test]
    fn a_saved_computer_round_trips_and_opens_with_its_secrets_and_key() {
        let path = scratch("round-trip");
        let store = Store::at(Some(path.clone()), Credentials::memory());
        assert!(store.computers().is_empty());
        assert!(store.last().is_none());
        let first = issued("mini.tailnet.ts.net");
        let saved = store.save(&first, Some("Studio mini")).unwrap();
        assert_eq!(saved.label(), "Studio mini");
        assert_eq!(saved.host(), "mini.tailnet.ts.net");
        assert_eq!(store.computers(), vec![saved.clone()]);
        assert_eq!(store.last(), Some(saved.clone()));

        let opened = store.open(&saved.endpoint, true).unwrap();
        assert_eq!(opened.configuration["token"], token());
        assert_eq!(opened.configuration["chain_pem"], CHAIN);
        assert_eq!(opened.configuration["resume"], true);
        assert_eq!(opened.configuration["name"], "Studio mini");
        assert_eq!(opened.signer.public_point(), first.key.public_point());
        let parsed: Configuration = serde_json::from_value(opened.configuration).unwrap();
        assert!(parsed.target_with_identity(Some(opened.signer)).is_ok());

        // A second pairing lists first and opens next; the first stays.
        let other = store.save(&issued("laptop.local"), None).unwrap();
        assert_eq!(store.computers(), vec![other.clone(), saved.clone()]);
        assert_eq!(store.last(), Some(other));
        store.open(&saved.endpoint, false).unwrap();
        assert_eq!(store.last(), Some(saved));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn secrets_and_keys_never_reach_the_computers_file() {
        let path = scratch("secrets");
        let store = Store::at(Some(path.clone()), Credentials::memory());
        let staged = issued("mini.local");
        store.save(&staged, Some("mini")).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("quic://mini.local:8788"));
        assert!(!text.contains(&token()), "the token stays in the key store");
        assert!(
            !text.contains("CERTIFICATE"),
            "the chain stays in the key store"
        );
        assert!(!text.contains("chain_pem") && !text.contains("\"token\""));
        let pkcs8_prefix = hex(&staged.key.pkcs8()[..8]);
        assert!(!text.contains(&pkcs8_prefix));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn forgetting_removes_the_record_secrets_and_unshared_key() {
        let credentials = Credentials::memory();
        let store = Store::at(None, credentials.clone());
        // Without a file nothing lists, but secrets still land in the store.
        let staged = issued("mini.local");
        let saved = store.save(&staged, None).unwrap();
        assert!(
            credentials
                .read(&secret_service(&saved.endpoint))
                .unwrap()
                .is_some()
        );

        let path = scratch("forget");
        let store = Store::at(Some(path.clone()), credentials.clone());
        let saved = store.save(&staged, None).unwrap();
        store.forget(&saved.endpoint).unwrap();
        assert!(store.computers().is_empty());
        assert!(store.last().is_none());
        assert!(
            credentials
                .read(&secret_service(&saved.endpoint))
                .unwrap()
                .is_none()
        );
        assert!(Keys::new(credentials).load(&saved.key_id).is_err());
        assert!(store.open(&saved.endpoint, false).is_err());
        store.forget(&saved.endpoint).unwrap();
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_chain_that_is_not_pem_is_refused_before_anything_is_written() {
        let credentials = Credentials::memory();
        let path = scratch("refused");
        let store = Store::at(Some(path.clone()), credentials.clone());
        let mut bad = issued("mini.local");
        bad.chain_pem = "not a chain".to_owned();
        assert!(store.save(&bad, None).is_err());
        assert!(!path.exists());
        assert!(Keys::new(credentials).load(&bad.key.key_id()).is_err());
    }

    #[test]
    fn banners_call_a_host_by_its_first_label() {
        assert_eq!(banner_name("mini.tailnet.ts.net"), "mini");
        assert_eq!(banner_name("Studio mini"), "Studio mini");
        assert_eq!(banner_name("192.168.1.2"), "192.168.1.2");
    }
}
