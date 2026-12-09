//! The merged host row and `phux host ls` rendering (table and JSON).

use std::path::PathBuf;
use std::process::ExitCode;

use super::super::json_err::{self};
use super::super::remote::{self};
use super::super::satellite as satellite_registry;

use super::HostRole;
use super::add::registry_failure;

/// One merged view of an entry from either registry, shaped for the table
/// and the JSON document.
#[derive(Debug)]
pub(super) struct HostRow {
    pub(super) name: String,
    pub(super) role: HostRole,
    pub(super) endpoint: String,
    /// `Some` for satellites; `None` for remotes, whose schema has no
    /// enabled bit.
    pub(super) enabled: Option<bool>,
    pub(super) token_file: Option<PathBuf>,
    pub(super) cert_fingerprint: Option<String>,
    /// Remote only: the TLS server name dials offer (a relay route).
    pub(super) tls_server_name: Option<String>,
    /// `Some` only for remotes; a hub-dialed satellite link has no arrival
    /// to attach.
    pub(super) session: Option<String>,
    /// Remote only: the ssh destination the entry was enrolled through.
    pub(super) ssh: Option<String>,
    /// Remote only: a paired direct route kept beside an `ssh://` or `wss://`
    /// endpoint.
    pub(super) direct: Option<String>,
    /// Remote only: the enrolled workload client certificate chain.
    pub(super) client_cert: Option<PathBuf>,
    /// Remote only: its private key's path (never its bytes).
    pub(super) client_key: Option<PathBuf>,
    /// The palette id overriding the hashed colour: the entry's own, else
    /// the one the same name carries in the other role ([`share_colors`]).
    pub(super) color: Option<String>,
}

impl HostRow {
    pub(super) fn from_remote(entry: remote::RemoteEntry) -> Self {
        Self {
            name: entry.name,
            role: HostRole::Remote,
            endpoint: entry.endpoint,
            // A remote has a state only once it is paused.
            enabled: entry.paused.then_some(false),
            token_file: entry.token_file,
            cert_fingerprint: entry.cert_fingerprint,
            tls_server_name: entry.tls_server_name,
            session: entry.session,
            ssh: entry.ssh,
            direct: entry.direct,
            client_cert: entry.client_cert,
            client_key: entry.client_key,
            color: entry.color,
        }
    }

    /// A just-written remote; its colour is whatever the entry already had,
    /// since an add or renew never touches it.
    pub(super) fn from_new_remote(new: remote::NewRemote) -> Self {
        let color = remote::load_registry()
            .ok()
            .and_then(|entries| entries.into_iter().find(|entry| entry.name == new.name))
            .and_then(|entry| entry.color);
        Self {
            name: new.name,
            role: HostRole::Remote,
            endpoint: new.endpoint,
            enabled: None,
            token_file: new.token_file,
            cert_fingerprint: new.cert_fingerprint,
            tls_server_name: new.tls_server_name,
            session: new.session,
            ssh: new.ssh,
            direct: new.direct,
            client_cert: new.client_cert,
            client_key: new.client_key,
            color,
        }
    }

    pub(super) fn from_satellite(entry: satellite_registry::SatelliteEntry) -> Self {
        Self {
            name: entry.name,
            role: HostRole::Satellite,
            endpoint: entry.endpoint,
            enabled: Some(entry.enabled),
            token_file: entry.token_file,
            cert_fingerprint: entry.cert_fingerprint,
            tls_server_name: None,
            session: None,
            ssh: None,
            direct: None,
            client_cert: None,
            client_key: None,
            color: entry.color,
        }
    }
}

impl HostRow {
    /// [`auth_display`] for this row. An `iroh://` host has no leaf pin: its
    /// pin is the server's CA, filed in known-authorities under its endpoint
    /// id, and without it the dial is refused.
    pub(super) fn auth(&self) -> &'static str {
        self.auth_beside(&phux_config::loader::config_path())
    }

    /// [`Self::auth`] against the known-authorities beside `config`.
    pub(super) fn auth_beside(&self, config: &std::path::Path) -> &'static str {
        let pinned = crate::commands::remote::Endpoint::iroh_id(&self.endpoint).map_or_else(
            || self.cert_fingerprint.is_some(),
            |id| {
                phux_client_runtime::target::AuthorityPin::from_store(config, Some(&id), None)
                    .ca
                    .is_some()
            },
        );
        auth_display(&self.endpoint, self.token_file.is_some(), pinned)
    }

    /// Where the client key is: `file` for a PEM key, `hardware` for one
    /// this machine's Secure Enclave holds, `None` with no key.
    pub(super) fn key_kind(&self) -> Option<&'static str> {
        let key = self.client_key.as_deref()?;
        Some(if phux_client_runtime::hardware_key::is_hardware_key(key) {
            "hardware"
        } else {
            "file"
        })
    }
}

/// One host name, one colour: a name registered as both a remote and a
/// satellite with an override on only one role takes it in both; a role
/// with its own override keeps it.
pub(super) fn share_colors(rows: &mut [HostRow]) {
    let picked: std::collections::HashMap<String, String> = rows
        .iter()
        .filter_map(|row| Some((row.name.clone(), row.color.clone()?)))
        .collect();
    for row in rows.iter_mut().filter(|row| row.color.is_none()) {
        row.color = picked.get(&row.name).cloned();
    }
}

/// `phux host ls`.
pub(super) fn run_list(role: Option<HostRole>, json: bool) -> ExitCode {
    // Both registries load even when `--role` filters, so a shared name's
    // colour is the same in either listing; only the wanted one may fail it.
    let wanted = |want: HostRole| role.is_none_or(|role| role == want);
    let mut rows = Vec::new();
    match remote::load_registry() {
        Ok(entries) => rows.extend(entries.into_iter().map(HostRow::from_remote)),
        Err(err) if wanted(HostRole::Remote) => {
            return json_err::emit(json, &registry_failure(err), 1);
        }
        Err(_) => {}
    }
    match satellite_registry::load_registry() {
        Ok(entries) => rows.extend(entries.into_iter().map(HostRow::from_satellite)),
        Err(err) if wanted(HostRole::Satellite) => {
            return json_err::emit(json, &registry_failure(err), 1);
        }
        Err(_) => {}
    }
    share_colors(&mut rows);
    rows.retain(|row| wanted(row.role));
    sort_rows(&mut rows);

    if json {
        // The theme a client wears while viewing each host, when one is set.
        let cfg = phux_config::loader::load().unwrap_or_default();
        let hosts: Vec<_> = rows
            .iter()
            .map(|row| {
                let mut json = row_json(row);
                json["theme"] = cfg.host_theme(Some(&row.name)).into();
                json
            })
            .collect();
        return crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "hosts": hosts,
            "local": {
                "name": phux_config::instance::local_host_name(),
                "color": super::color::local_color(),
                "theme": cfg.host_theme(None),
                "cert_fingerprint": local_fingerprint(),
            },
        }));
    }
    if rows.is_empty() {
        outln!("{}", empty_state(role));
        return ExitCode::SUCCESS;
    }
    out!("{}", render_table(&rows));
    ExitCode::SUCCESS
}

/// The certificate pin this machine's server presents, as `phux pair` prints
/// it; `None` until a certificate exists. Public: a paired device already
/// holds it, which is how a handoff names this machine to one.
fn local_fingerprint() -> Option<String> {
    use phux_server::transport::tls;
    let (cert, _) = tls::operator_tls_paths(|var| std::env::var_os(var));
    tls::cert_fingerprint(&cert.unwrap_or_else(tls::default_cert_path)).ok()
}

/// Merged ordering: by name, remotes before satellites on a name shared by
/// both registries — stable regardless of config-file entry order, so the
/// table (and diffs of it) do not reshuffle when an entry is re-added.
pub(super) fn sort_rows(rows: &mut [HostRow]) {
    rows.sort_by(|a, b| a.name.cmp(&b.name).then(a.role.cmp(&b.role)));
}

/// The teaching empty state: name the command that fills the table, per
/// role when the listing was filtered.
pub(super) const fn empty_state(role: Option<HostRole>) -> &'static str {
    match role {
        None => {
            "No hosts registered.\n\
             Add a machine you can ssh to with `phux host add me@HOST`; it is set up end to end.\n\
             Add a satellite this hub dials with `phux host add --role satellite me@HOST`."
        }
        Some(HostRole::Remote) => {
            "No remote hosts registered.\n\
             Add a machine you can ssh to with `phux host add me@HOST`; it is set up end to end."
        }
        Some(HostRole::Satellite) => {
            "No satellite hosts registered.\n\
             Add one with `phux host add --role satellite me@HOST`."
        }
    }
}

/// How the link authenticates, classified from the endpoint's transport and
/// the entry's auth material. `ssh://` rides the operator's existing ssh
/// trust; the paired transports report which halves of the token + pin pair
/// are on file.
pub(super) fn auth_display(endpoint: &str, has_token: bool, has_pin: bool) -> &'static str {
    if endpoint.trim().starts_with("ssh://") {
        return "ssh";
    }
    if phux_server::hub::is_inbound_endpoint(endpoint) {
        // The satellite dials in with the credential its ticket enrolled.
        return "cert";
    }
    match (has_token, has_pin) {
        (true, true) => "token+pin",
        (false, true) => "pin",
        (true, false) => "token",
        (false, false) => "none",
    }
}

/// The human table: NAME / ROLE / ENDPOINT / STATE / AUTH / KEY, one header
/// line, one row per entry, each column as wide as its widest cell. KEY is
/// where the client key is (`file`, `hardware`), or `-` with none.
pub(super) fn render_table(rows: &[HostRow]) -> String {
    use std::fmt::Write as _;

    let header = ["NAME", "ROLE", "ENDPOINT", "STATE", "AUTH", "KEY"].map(str::to_owned);
    let cells: Vec<[String; 6]> = std::iter::once(header)
        .chain(rows.iter().map(table_cells))
        .collect();
    let mut widths = [0_usize; 6];
    for row in &cells {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.chars().count());
        }
    }
    let mut out = String::new();
    for row in &cells {
        let mut line = String::new();
        for (cell, width) in row.iter().zip(widths) {
            let _ = write!(line, "{cell:<width$}  ");
        }
        let _ = writeln!(out, "{}", line.trim_end());
    }
    out
}

/// One entry's table cells, in header order.
fn table_cells(row: &HostRow) -> [String; 6] {
    let state = match row.enabled {
        None => "-",
        Some(true) => "enabled",
        Some(false) if row.role == HostRole::Remote => "paused",
        Some(false) => "disabled",
    };
    let auth = row.auth();
    [
        row.name.clone(),
        row.role.as_str().to_owned(),
        endpoint_cell(row),
        state.to_owned(),
        auth.to_owned(),
        row.key_kind().unwrap_or("-").to_owned(),
    ]
}

/// The endpoint, naming the relay route a QUIC entry dials through.
fn endpoint_cell(row: &HostRow) -> String {
    match &row.tls_server_name {
        Some(route) if row.endpoint.starts_with("quic://") => {
            format!("{} (relay route {route})", row.endpoint)
        }
        _ => row.endpoint.clone(),
    }
}

pub(super) fn row_json(row: &HostRow) -> serde_json::Value {
    serde_json::json!({
        "name": row.name,
        "role": row.role.as_str(),
        "endpoint": row.endpoint,
        "enabled": row.enabled,
        // Auth material by reference only: the token-file *path* is
        // machine-readable, the token bytes behind it never appear.
        "token_file": row.token_file.as_ref().map(|p| p.display().to_string()),
        "cert_fingerprint": row.cert_fingerprint,
        "tls_server_name": row.tls_server_name,
        "session": row.session,
        "ssh": row.ssh,
        "direct": row.direct,
        // Paths only, like the token file: the key bytes never appear.
        "client_cert": row.client_cert.as_ref().map(|p| p.display().to_string()),
        "client_key": row.client_key.as_ref().map(|p| p.display().to_string()),
        "client_key_kind": row.key_kind(),
        "color": phux_config::host_color::resolve(&row.name, row.color.as_deref()),
    })
}
