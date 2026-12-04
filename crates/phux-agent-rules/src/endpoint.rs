//! Where an agent kind's own server registers itself, from the optional
//! `[endpoint]` table of its manifest. The server answers
//! `AGENT_SESSION_ENDPOINT` for a session whose provider is that kind.
//!
//! ```toml
//! [endpoint]
//! # The registration file, relative to a directory the program's own
//! # environment names (`dir-env`), else to `$HOME` (`home-default`).
//! files = [{ dir-env = "XDG_STATE_HOME", home-default = ".local/state", path = "acme/service.json" }]
//! url-field = "url"            # a loopback `http://` URL
//! password-field = "password"  # optional; absent from the file: no auth
//! pid-field = "pid"            # optional; the service's process, for staleness
//! auth = { scheme = "basic", username = "acme" }
//! private-flags = ["--standalone", "--server"]  # argv that means "not the shared service"
//! ```
//!
//! This module only reads data: the server reads the program's environment,
//! the file, and the process table. A manifest whose table is invalid has no
//! endpoint; an override manifest without the table keeps the built-in one.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;

use crate::rules::{ManifestSpec, manifest_texts};

/// Longest field name, user name, flag, or environment variable name.
const MAX_NAME_BYTES: usize = 64;
/// Longest relative path.
const MAX_PATH_BYTES: usize = 256;
/// Most candidate files, and most private flags.
const MAX_ENTRIES: usize = 8;

/// A manifest's `[endpoint]` table, as written in TOML.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub(crate) struct EndpointTable {
    files: Vec<FileTable>,
    url_field: String,
    #[serde(default)]
    password_field: Option<String>,
    #[serde(default)]
    pid_field: Option<String>,
    auth: AuthTable,
    #[serde(default)]
    private_flags: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
struct FileTable {
    #[serde(default)]
    dir_env: Option<String>,
    home_default: String,
    path: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "scheme", rename_all = "kebab-case", deny_unknown_fields)]
enum AuthTable {
    None,
    Basic { username: String },
}

/// One candidate registration file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointFile {
    /// The environment variable naming the base directory, when set and
    /// absolute in the program's environment.
    pub dir_env: Option<String>,
    /// The base directory relative to `$HOME` otherwise.
    pub home_default: PathBuf,
    /// The file relative to the base directory.
    pub path: PathBuf,
}

/// How a client authenticates to the provider's server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EndpointAuthSpec {
    /// No credential.
    None,
    /// HTTP Basic with this user name and the file's password.
    Basic {
        /// The user name.
        username: String,
    },
}

/// One agent kind's validated endpoint data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointSpec {
    /// The manifest kind slug, matched against a session's provider.
    pub kind: String,
    /// The manifest's program names, lowercased: which process in a pane
    /// is the provider's own ([`Self::names_program`]).
    pub binaries: Vec<String>,
    /// Candidate files, in order: the first that exists is read.
    pub files: Vec<EndpointFile>,
    /// The JSON field holding the URL.
    pub url_field: String,
    /// The JSON field holding the password, if any.
    pub password_field: Option<String>,
    /// The JSON field holding the service's process id, if any.
    pub pid_field: Option<String>,
    /// How to authenticate.
    pub auth: EndpointAuthSpec,
    /// Arguments that mean the program runs a server of its own: an exact
    /// match, or `FLAG=...`.
    pub private_flags: Vec<String>,
}

/// What a registration file says.
#[derive(Clone, PartialEq, Eq)]
pub struct Registration {
    /// The URL, unvalidated.
    pub url: String,
    /// The password, when the file has one.
    pub password: Option<String>,
    /// The service's process id, when the spec names the field.
    pub pid: Option<i32>,
}

impl std::fmt::Debug for Registration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Registration")
            .field("url", &self.url)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("pid", &self.pid)
            .finish()
    }
}

/// Why a registration file's bytes are not a [`Registration`]. Never
/// carries a value from the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistrationError {
    /// Not a JSON object.
    NotJson,
    /// The named field is absent or not a string (a number, for the pid).
    Field(&'static str),
}

impl std::fmt::Display for RegistrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotJson => f.write_str("the registration is not a JSON object"),
            Self::Field(which) => {
                write!(f, "the registration's {which} field is missing or mistyped")
            }
        }
    }
}

impl EndpointSpec {
    /// The environment variables [`Self::candidates`] reads: `HOME` and
    /// each file's `dir-env`.
    #[must_use]
    pub fn env_names(&self) -> Vec<&str> {
        let mut names = vec!["HOME"];
        for file in &self.files {
            if let Some(name) = file.dir_env.as_deref()
                && !names.contains(&name)
            {
                names.push(name);
            }
        }
        names
    }

    /// The candidate files under `env` (the program's environment), in
    /// order. A `dir-env` that is unset, empty, or relative falls back to
    /// `$HOME/home-default`, as XDG says; without an absolute `HOME` that
    /// candidate is skipped.
    pub fn candidates<'a>(&self, env: impl Fn(&str) -> Option<&'a str>) -> Vec<PathBuf> {
        let home = env("HOME").filter(|home| home.starts_with('/'));
        self.files
            .iter()
            .filter_map(|file| {
                let named = file
                    .dir_env
                    .as_deref()
                    .and_then(&env)
                    .filter(|dir| dir.starts_with('/'));
                let base = named
                    .map(PathBuf::from)
                    .or_else(|| home.map(|home| Path::new(home).join(&file.home_default)))?;
                Some(base.join(&file.path))
            })
            .collect()
    }

    /// Whether `argv` is one of the provider's programs: its first word's
    /// file name, without a login dash, is one of [`Self::binaries`].
    #[must_use]
    pub fn names_program(&self, argv: &[String]) -> bool {
        let Some(first) = argv.first() else {
            return false;
        };
        let name = first.rsplit('/').next().unwrap_or(first);
        let name = name.trim_start_matches('-').to_lowercase();
        self.binaries.contains(&name)
    }

    /// Whether `argv` says the program runs a server of its own.
    #[must_use]
    pub fn runs_private_server(&self, argv: &[String]) -> bool {
        argv.iter().skip(1).any(|arg| {
            self.private_flags.iter().any(|flag| {
                arg == flag
                    || arg
                        .strip_prefix(flag.as_str())
                        .is_some_and(|rest| rest.starts_with('='))
            })
        })
    }

    /// Read a registration from a file's bytes.
    ///
    /// # Errors
    ///
    /// [`RegistrationError`] when the bytes are not a JSON object or a named
    /// field is absent or mistyped. A password field the file lacks is no
    /// password, not an error.
    pub fn read_registration(&self, bytes: &[u8]) -> Result<Registration, RegistrationError> {
        let serde_json::Value::Object(map) = serde_json::from_slice::<serde_json::Value>(bytes)
            .map_err(|_| RegistrationError::NotJson)?
        else {
            return Err(RegistrationError::NotJson);
        };
        let url = match map.get(&self.url_field) {
            Some(serde_json::Value::String(url)) => url.clone(),
            _ => return Err(RegistrationError::Field("url")),
        };
        let password = match self.password_field.as_ref().map(|field| map.get(field)) {
            None | Some(None | Some(serde_json::Value::Null)) => None,
            Some(Some(serde_json::Value::String(password))) => Some(password.clone()),
            Some(Some(_)) => return Err(RegistrationError::Field("password")),
        };
        let pid = match self.pid_field.as_ref().map(|field| map.get(field)) {
            None => None,
            Some(value) => Some(
                value
                    .and_then(serde_json::Value::as_i64)
                    .and_then(|pid| i32::try_from(pid).ok())
                    .filter(|pid| *pid > 0)
                    .ok_or(RegistrationError::Field("pid"))?,
            ),
        };
        Ok(Registration { url, password, pid })
    }
}

/// The endpoint data for sessions whose provider is `provider`, if its
/// manifest has any.
#[must_use]
pub fn for_provider(provider: &str) -> Option<&'static EndpointSpec> {
    all().iter().find(|spec| spec.kind == provider)
}

/// Every loaded endpoint spec, by kind.
fn all() -> &'static [EndpointSpec] {
    static SPECS: std::sync::OnceLock<Vec<EndpointSpec>> = std::sync::OnceLock::new();
    SPECS.get_or_init(|| build(manifest_texts()))
}

/// Fold manifest sources, in load order, into the endpoint table.
pub(crate) fn build(sources: Vec<(String, String)>) -> Vec<EndpointSpec> {
    let mut by_kind: BTreeMap<String, EndpointSpec> = BTreeMap::new();
    for (source, text) in sources {
        let Ok(spec) = toml::from_str::<ManifestSpec>(&text) else {
            continue;
        };
        let Some(table) = spec.endpoint.as_ref() else {
            continue;
        };
        match compile(&spec.kind, &spec.binaries, table) {
            Some(endpoint) => {
                by_kind.insert(endpoint.kind.clone(), endpoint);
            }
            None => {
                tracing::warn!(%source, kind = %spec.kind, "agent manifest: invalid [endpoint] table ignored");
            }
        }
    }
    by_kind.into_values().collect()
}

fn name_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NAME_BYTES && name.bytes().all(|b| b.is_ascii_graphic())
}

fn env_name_ok(name: &str) -> bool {
    name_ok(name) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// A relative path of normal components only: no root, `..`, or `.`.
fn relative_ok(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_PATH_BYTES
        && Path::new(path)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

fn compile(kind: &str, binaries: &[String], table: &EndpointTable) -> Option<EndpointSpec> {
    if table.files.is_empty() || table.files.len() > MAX_ENTRIES {
        return None;
    }
    let files = table
        .files
        .iter()
        .map(|file| {
            let env_ok = file.dir_env.as_deref().is_none_or(env_name_ok);
            (env_ok && relative_ok(&file.home_default) && relative_ok(&file.path)).then(|| {
                EndpointFile {
                    dir_env: file.dir_env.clone(),
                    home_default: PathBuf::from(&file.home_default),
                    path: PathBuf::from(&file.path),
                }
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let fields_ok = name_ok(&table.url_field)
        && table.password_field.as_deref().is_none_or(name_ok)
        && table.pid_field.as_deref().is_none_or(name_ok);
    let flags_ok = table.private_flags.len() <= MAX_ENTRIES
        && table
            .private_flags
            .iter()
            .all(|flag| name_ok(flag) && flag.starts_with('-'));
    let auth = match &table.auth {
        AuthTable::None => EndpointAuthSpec::None,
        AuthTable::Basic { username } if name_ok(username) && !username.contains(':') => {
            EndpointAuthSpec::Basic {
                username: username.clone(),
            }
        }
        AuthTable::Basic { .. } => return None,
    };
    // A password with nowhere to go, or Basic with no password field, is a
    // manifest mistake.
    let auth_ok = matches!(auth, EndpointAuthSpec::None) == table.password_field.is_none();
    (fields_ok && flags_ok && auth_ok).then(|| EndpointSpec {
        kind: kind.to_owned(),
        binaries: binaries.iter().map(|name| name.to_lowercase()).collect(),
        files,
        url_field: table.url_field.clone(),
        password_field: table.password_field.clone(),
        pid_field: table.pid_field.clone(),
        auth,
        private_flags: table.private_flags.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::{EndpointAuthSpec, RegistrationError, build};

    fn source(text: &str) -> (String, String) {
        ("test".to_owned(), text.to_owned())
    }

    const TABLE: &str = "kind = 'acme'\nbinaries = ['acme']\n[endpoint]\n\
        files = [{ dir-env = 'XDG_STATE_HOME', home-default = '.local/state', path = 'acme/service.json' }]\n\
        url-field = 'url'\npassword-field = 'password'\npid-field = 'pid'\n\
        auth = { scheme = 'basic', username = 'acme' }\nprivate-flags = ['--standalone', '--server']\n";

    #[test]
    fn a_table_compiles_and_overrides_without_one_keep_it() {
        let built = build(vec![
            source(TABLE),
            source("kind = 'acme'\nbinaries = ['acme']\n"),
        ]);
        assert_eq!(built.len(), 1);
        let spec = &built[0];
        assert_eq!(spec.kind, "acme");
        assert_eq!(
            spec.auth,
            EndpointAuthSpec::Basic {
                username: "acme".to_owned()
            }
        );
        assert_eq!(spec.env_names(), ["HOME", "XDG_STATE_HOME"]);
    }

    #[test]
    fn the_providers_program_is_named_by_its_file_name() {
        let spec = build(vec![source(
            &TABLE.replace("['acme']", "['Acme', 'acme2']"),
        )])
        .remove(0);
        let argv = |args: &[&str]| args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
        for yes in [
            &["acme"][..],
            &["/opt/bin/acme", "acp"],
            &["-acme2"],
            &["ACME"],
        ] {
            assert!(spec.names_program(&argv(yes)), "{yes:?}");
        }
        for no in [&[][..], &["phux", "acme"], &["/acme/bin/node"], &["acme3"]] {
            assert!(!spec.names_program(&argv(no)), "{no:?}");
        }
    }

    #[test]
    fn invalid_tables_have_no_endpoint() {
        for bad in [
            TABLE.replace("acme/service.json", "../escape.json"),
            TABLE.replace("acme/service.json", "/etc/passwd"),
            TABLE.replace("'.local/state'", "'/abs'"),
            TABLE.replace("XDG_STATE_HOME", "XDG STATE"),
            TABLE.replace("username = 'acme'", "username = 'a:b'"),
            TABLE.replace("'--standalone', ", "'standalone', "),
            TABLE.replace("password-field = 'password'\n", ""),
            TABLE.replace("scheme = 'basic', username = 'acme'", "scheme = 'none'"),
            TABLE.replace("files = [", "files = []\nunused = ["),
        ] {
            assert!(build(vec![source(&bad)]).is_empty(), "{bad}");
        }
    }

    #[test]
    fn candidates_follow_the_programs_environment() {
        let spec = build(vec![source(TABLE)]).remove(0);
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| *value)
            }
        };
        assert_eq!(
            spec.candidates(env(&[("HOME", "/h"), ("XDG_STATE_HOME", "/x/state")])),
            [std::path::PathBuf::from("/x/state/acme/service.json")]
        );
        assert_eq!(
            spec.candidates(env(&[("HOME", "/h"), ("XDG_STATE_HOME", "relative")])),
            [std::path::PathBuf::from(
                "/h/.local/state/acme/service.json"
            )]
        );
        assert_eq!(
            spec.candidates(env(&[("HOME", "/h")])),
            [std::path::PathBuf::from(
                "/h/.local/state/acme/service.json"
            )]
        );
        assert!(spec.candidates(env(&[("HOME", "rel")])).is_empty());
    }

    #[test]
    fn private_flags_match_exactly_or_with_a_value() {
        let spec = build(vec![source(TABLE)]).remove(0);
        let argv = |args: &[&str]| args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
        assert!(spec.runs_private_server(&argv(&["acme", "--standalone"])));
        assert!(spec.runs_private_server(&argv(&["acme", "--server", "http://x"])));
        assert!(spec.runs_private_server(&argv(&["acme", "--server=http://x"])));
        assert!(!spec.runs_private_server(&argv(&["acme", "--serverless"])));
        assert!(
            !spec.runs_private_server(&argv(&["--standalone"])),
            "argv0 is not a flag"
        );
        assert!(!spec.runs_private_server(&argv(&["acme", "acp"])));
    }

    #[test]
    fn registrations_read_named_fields_and_never_print_the_password() {
        let spec = build(vec![source(TABLE)]).remove(0);
        let read = |json: &str| spec.read_registration(json.as_bytes());
        let ok = read(r#"{"url":"http://127.0.0.1:1","password":"hunter2","pid":42,"id":"x"}"#)
            .expect("reads");
        assert_eq!(ok.url, "http://127.0.0.1:1");
        assert_eq!(ok.password.as_deref(), Some("hunter2"));
        assert_eq!(ok.pid, Some(42));
        assert!(!format!("{ok:?}").contains("hunter2"));
        let open = read(r#"{"url":"http://127.0.0.1:1","pid":42}"#).expect("no password");
        assert_eq!(open.password, None);
        assert_eq!(read("[1]"), Err(RegistrationError::NotJson));
        assert_eq!(read("{"), Err(RegistrationError::NotJson));
        assert_eq!(read(r#"{"pid":1}"#), Err(RegistrationError::Field("url")));
        assert_eq!(
            read(r#"{"url":"u","password":5,"pid":1}"#),
            Err(RegistrationError::Field("password"))
        );
        assert_eq!(read(r#"{"url":"u"}"#), Err(RegistrationError::Field("pid")));
        assert_eq!(
            read(r#"{"url":"u","pid":-1}"#),
            Err(RegistrationError::Field("pid"))
        );
    }

    /// The shipped endpoint data: one entry per provider that has one.
    #[test]
    fn builtin_endpoints_are_valid() {
        let built = build(
            crate::rules::BUILTIN_MANIFESTS
                .iter()
                .map(|(kind, text)| ((*kind).to_owned(), (*text).to_owned()))
                .collect(),
        );
        let with_tables = crate::rules::BUILTIN_MANIFESTS
            .iter()
            .filter(|(_, text)| text.contains("\n[endpoint]"))
            .count();
        assert!(with_tables >= 1);
        assert_eq!(
            built.len(),
            with_tables,
            "every shipped [endpoint] table compiles"
        );
    }
}
