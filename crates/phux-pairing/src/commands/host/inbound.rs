//! Reverse enrollment: `phux host ticket NAME` on a hub, and `phux host
//! join CODE` on a machine the hub cannot dial.
//!
//! `ticket` mints a single-use satellite ticket into the workload store,
//! registers `[[satellites]] NAME` as `inbound://`, and prints the join code.
//! `join` enrolls a key it generates with that code, records `[[uplink]]`,
//! and rings the local server, which dials the hub at once.
//!
//! `--mail-only` and `--share-only` register no `inbound://` entry and
//! record a `link` the server never dials. A full ticket writes `link =
//! "full"` on the satellite entry: that positive marker is what later
//! admits the machine on the share channel.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_config::UplinkLink;
use phux_config::loader as config_loader;
use phux_edge::uplink::{JoinCode, Joined};
use phux_edge::workload::{WorkloadPaths, tickets};
use toml_edit::{TableLike, value};

use super::super::json_err::{self, CliError, Refusal, codes};
use super::super::satellite as satellite_registry;
use super::super::toml_registry;
use super::add::registry_failure;
use super::hub::{HubReload, add_hub_reload, reload_local_hub};
use crate::output::quoted;

/// The `config.toml` key the uplink registry owns.
const UPLINK_KEY: &str = "uplink";

mod flags;
mod ticket;
pub(crate) use ticket::{TicketMode, ticket};

/// `phux host ticket NAME`.
pub(super) fn run_ticket(
    name: &str,
    hub: Option<&str>,
    minutes: i64,
    mode: TicketMode,
    json: bool,
) -> ExitCode {
    match mode {
        TicketMode::Invalid(err) => json_err::emit(json, &err, 2),
        mode => match ticket::mint(name, hub, minutes, &mode) {
            Ok(minted) => report_ticket(&minted, json),
            Err(err) => json_err::emit(json, &err, 1),
        },
    }
}

/// The config, workload store, and server certificate a mint or revocation
/// uses. Tests pass a scratch copy; the process default is [`HubFiles::from_env`].
#[derive(Debug, Clone)]
pub(super) struct HubFiles {
    pub(super) config: PathBuf,
    pub(super) workload: WorkloadPaths,
    pub(super) cert: PathBuf,
}

impl HubFiles {
    pub(super) fn from_env() -> Self {
        let cert = std::env::var_os("PHUX_WS_TLS_CERT")
            .map_or_else(phux_edge::transport::tls::default_cert_path, PathBuf::from);
        Self {
            config: config_loader::config_path(),
            workload: WorkloadPaths::from_env(),
            cert,
        }
    }
}

/// A minted ticket and where it was registered.
struct Minted {
    name: String,
    ticket: tickets::MintedTicket,
    code: JoinCode,
    /// The entry's enabled state, kept from an existing `inbound://` entry.
    enabled: bool,
    /// What the join code tells the other machine to record.
    link: UplinkLink,
    reload: HubReload,
}

/// Validate everything, mint the ticket, then register the entry: a bad
/// argument or a conflicting entry leaves the store and `config.toml`
/// untouched.
/// Whether NAME's `inbound://` entry is enabled: `true` for a new name, the
/// existing state for an `inbound://` entry when `adopt_inbound` is set. A
/// name registered under any other endpoint is refused, so a ticket never
/// silently replaces a dialed satellite or drops its auth material. An
/// `inbound://` name is refused the same way without `adopt_inbound`, as a
/// mail invitation mints.
fn inbound_entry_enabled(config: &Path, name: &str, adopt_inbound: bool) -> Result<bool, CliError> {
    let existing = satellite_registry::load_registry_from(config)
        .map_err(registry_failure)?
        .into_iter()
        .find(|entry| entry.name == name);
    match existing {
        None => Ok(true),
        Some(entry) if phux_edge::hub::is_inbound_endpoint(&entry.endpoint) && adopt_inbound => {
            Ok(entry.enabled)
        }
        Some(entry) if phux_edge::hub::is_inbound_endpoint(&entry.endpoint) => Err(CliError::new(
            codes::REGISTRY,
            format!(
                "satellite {name} is already registered as inbound://, and this mint will \
                     not adopt it",
                name = crate::output::quoted(name)
            ),
            "pick another name",
        )),
        Some(entry) => Err(CliError::new(
            codes::REGISTRY,
            format!(
                "satellite {name} is already registered at {}, which this hub dials",
                entry.endpoint,
                name = crate::output::quoted(name)
            ),
            "pick another name, or run `phux host rm NAME` first to replace it with an \
             inbound satellite",
        )),
    }
}

/// The workload CA fingerprint `cert` chains to.
fn pinned_authority(cert: &Path) -> Result<String, CliError> {
    phux_edge::transport::tls::presented_authority(cert)
        .ok()
        .flatten()
        .ok_or_else(|| {
            CliError::new(
                codes::WORKLOAD,
                "this server's certificate was not issued by its workload CA, so a satellite has \
                 nothing to pin",
                "run `phux workload authority --rotate`, restart the server, and mint again",
            )
        })
}

/// Only a hub that verifies workload certificates offers the satellite ALPN
///, so a ticket minted for any other would enroll a satellite the
/// hub then refuses.
fn require_paired(config: &Path) -> Result<(), CliError> {
    let config =
        config_loader::load_from(config).map_err(|err| registry_failure(err.to_string()))?;
    if config.policy.mode == Some(phux_config::PolicyMode::Paired) {
        return Ok(());
    }
    Err(CliError::new(
        codes::WORKLOAD,
        "a hub adopts satellites only under `[policy] mode = \"paired\"`",
        "set `[policy] mode = \"paired\"` in config.toml, restart the server, and mint again",
    ))
}

fn live_hub_endpoint() -> Result<String, CliError> {
    let socket = phux_config::socket::default_socket_path();
    let no_route = |detail: String| {
        CliError::new(
            codes::NO_SERVER,
            detail,
            "start the hub with a routable --quic listener, or pass --hub HOST:PORT naming \
             the address the satellite dials",
        )
    };
    super::super::pair::advertised_quic_endpoint(&socket)
        .map_err(no_route)?
        .ok_or_else(|| {
            no_route("this server has no QUIC listener another machine can dial".to_owned())
        })
}

fn reject(message: String) -> CliError {
    CliError::new(
        codes::REGISTRY,
        message,
        "a satellite name is 1 to 255 characters with no '/', ':', or control character",
    )
}

fn report_ticket(minted: &Minted, json: bool) -> ExitCode {
    let link = minted.code.to_link();
    let expires = rfc3339(minted.ticket.expires_at);
    if json {
        let mut doc = serde_json::json!({
            "schema_version": 1,
            "satellite": minted.name,
            "ticket_id": minted.ticket.id,
            "expires_at": expires,
            "hub": minted.code.hub,
            "ca_fingerprint": minted.code.ca,
            "join_code": link,
            "enabled": minted.enabled,
            "link": minted.link.as_str(),
        });
        add_hub_reload(&mut doc, Some(&minted.reload));
        return crate::output::json(&doc);
    }
    match minted.link {
        UplinkLink::MailOnly => outln!(
            "Mail-only satellite {}: ticket {} (single use) expires {expires}. It reaches \
             this hub's mail and claims, and this hub reaches none of its terminals.",
            quoted(&minted.name),
            minted.ticket.id
        ),
        UplinkLink::ShareOnly => outln!(
            "Share-only machine {}: ticket {} (single use) expires {expires}. It reaches \
             this hub's share channel only, and this hub reaches none of its terminals.",
            quoted(&minted.name),
            minted.ticket.id
        ),
        UplinkLink::Full => {
            outln!(
                "Satellite {} registered as inbound:// (link = \"full\"); ticket {} (single use) expires {expires}.",
                quoted(&minted.name),
                minted.ticket.id
            );
            outln!("  {}", minted.reload.describe());
        }
    }
    if !minted.enabled {
        outln!(
            "  {} is disabled here; run `phux host enable {}` before it joins.",
            quoted(&minted.name),
            minted.name
        );
    }
    outln!();
    let join_flag = match minted.link {
        UplinkLink::MailOnly => " --mail-only",
        UplinkLink::ShareOnly => " --share-only",
        UplinkLink::Full => "",
    };
    outln!("On the machine, run `phux host join{join_flag} -` and paste this code:");
    outln!("  {link}");
    outln!(
        "(Passing the code as an argument also works, but leaves it in `ps` and shell history.)"
    );
    outln!();
    outln!(
        "The code is a secret until it is used. Withdraw it with `phux workload revoke {}`.",
        minted.ticket.id
    );
    ExitCode::SUCCESS
}

/// Revoke every satellite credential this hub issued to `name`.
///
/// # Errors
///
/// The workload registry could not be read or written. The error is the
/// caller's to surface.
pub(crate) fn revoke_satellite(name: &str) -> Result<usize, String> {
    phux_edge::workload::WorkloadRegistry::revoke_satellite(
        &WorkloadPaths::from_env().registry,
        name,
    )
    .map_err(|err| err.to_string())
}

/// A machine that was to see one share and nothing else.
fn no_shares() -> CliError {
    CliError::new(
        codes::UNSUPPORTED_SERVER,
        "`--share-only` is gone in phux 2.0",
        "`phux pair --only SHARE` on the computer that has the share prints a link to it alone, \
         and `phux host add NAME --code LINK` on the other takes it",
    )
}

/// `phux host join CODE`, or `phux host join -` to read CODE from stdin.
pub(super) fn run_join(code: &str, mail_only: bool, share_only: bool, json: bool) -> ExitCode {
    let joined = read_code(code)
        .map_err(|why| {
            no_code(
                why,
                "paste the whole code `phux host ticket NAME` printed on the hub",
            )
        })
        .and_then(|code| joins(&code, mail_only, share_only));
    let joined = match joined {
        Ok(joined) => joined,
        Err(no) => return no.emit(json),
    };
    let dir = uplinks();
    if let Err(err) = record_uplink(&joined, &dir) {
        return json_err::emit(json, &unrecorded_uplink(&joined, &err), 1);
    }
    report_joined(&joined, &reload_local_hub(), json)
}

/// Where the keys for hubs are.
fn uplinks() -> PathBuf {
    phux_config::instance::state_dir().join("uplinks")
}

fn no_code(why: impl Into<String>, remedy: &str) -> Refusal {
    Refusal::new(codes::USAGE_ERROR, why, remedy, 2)
}

/// Get a key for the hub that `code` is of, and its files. No entry names them
/// yet.
pub(crate) fn joins(code: &str, mail_only: bool, share_only: bool) -> Result<Joined, Refusal> {
    let code = JoinCode::parse(code).map_err(|why| {
        no_code(
            why,
            "paste the whole code `phux host ticket NAME` printed on the hub",
        )
    })?;
    // Before the code is used up.
    if share_only || code.link == UplinkLink::ShareOnly {
        return Err(Refusal::from_error(no_shares(), 2));
    }
    let link = flags::requested_link(code.link, mail_only)
        .map_err(|why| no_code(why, "pass flags that match the code"))?;
    let joined = super::super::build_cli_runtime()
        .map_err(|why| format!("could not build a runtime: {why}"))
        .and_then(|rt| rt.block_on(phux_edge::uplink::join(&code, &uplinks())));
    let mut joined = joined.map_err(|why| {
        let remedy = "mint a fresh code with `phux host ticket NAME` on the hub; a code works once \
                      and only for a few minutes. If a fresh one is refused too, phux on the \
                      hub may be too old to read this computer's key: update it there first";
        Refusal::new(
            codes::WORKLOAD,
            format!("could not join the hub: {why}"),
            remedy,
            1,
        )
    })?;
    joined.entry.link = link;
    Ok(joined)
}

/// The code argument, or one line of stdin for `-` so the single-use
/// secret stays out of `ps` and shell history.
fn read_code(arg: &str) -> Result<String, String> {
    use std::io::{BufRead as _, IsTerminal as _};
    if arg != "-" {
        return Ok(arg.to_owned());
    }
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        info!("Paste the join code from `phux host ticket`:");
    }
    let mut line = String::new();
    stdin
        .lock()
        .read_line(&mut line)
        .map_err(|err| format!("could not read the join code from stdin: {err}"))?;
    Ok(line.trim().to_owned())
}

/// `value` as a TOML basic string, quoted and escaped for pasting.
fn toml_string(value: &impl std::fmt::Display) -> String {
    toml::Value::String(value.to_string()).to_string()
}

/// The ticket is spent and the hub holds the credential, so a failed
/// `config.toml` write names the stored identity and the entry to add by
/// hand instead of leaving the files with nothing pointing at them.
fn unrecorded_uplink(joined: &Joined, err: &str) -> CliError {
    let entry = &joined.entry;
    let server_name = entry
        .server_name
        .as_ref()
        .map_or_default(|name| format!("server-name = {}\n", toml_string(name)));
    let link = if entry.link.is_full() {
        String::new()
    } else {
        format!("\nlink = {}", toml_string(&entry.link.as_str()))
    };
    CliError::new(
        codes::REGISTRY,
        format!(
            "enrolled as credential {}, but could not record the uplink in config.toml: {err}",
            joined.credential
        ),
        format!(
            "add this entry to config.toml and run `phux config reload`:\n[[uplink]]\n\
             name = {}\nhub = {}\n{server_name}ca-fingerprint = {}\n\
             client-cert = {}\nclient-key = {}\nenabled = true{link}",
            toml_string(&entry.name),
            toml_string(&entry.hub),
            toml_string(&entry.ca_fingerprint),
            toml_string(&entry.client_cert.display()),
            toml_string(&entry.client_key.display()),
        ),
    )
}

/// Write `joined`'s `[[uplink]]` entry, replacing one for the same name and
/// hub, also where that hub had another address, and remove the identity files that entry named when this command
/// made them (the hub revoked that credential when it enrolled the new one).
fn record_uplink(joined: &Joined, dir: &Path) -> Result<(), String> {
    let entry = &joined.entry;
    let configured = config_loader::load().map_err(|err| err.to_string())?.uplink;
    let previous = configured
        .iter()
        .position(|old| old.name == entry.name && is_same_hub(old, entry));
    let replaced = previous.and_then(|index| configured.get(index).cloned());
    toml_registry::upsert_machine(
        &config_loader::config_path(),
        UPLINK_KEY,
        || Ok(previous),
        |table| fill_uplink(table, entry),
    )?;
    if let Some(old) = replaced.filter(|old| old.client_key != entry.client_key) {
        for path in [&old.client_key, &old.client_cert] {
            if path.starts_with(dir) {
                phux_edge::workload::remove_owned_file(path);
            }
        }
    }
    Ok(())
}

/// By its address, or by its CA: the address changes with the port, as when
/// phux 1.x starts or stops beside it.
fn is_same_hub(old: &phux_config::UplinkConfigEntry, new: &phux_config::UplinkConfigEntry) -> bool {
    old.hub == new.hub || old.ca_fingerprint == new.ca_fingerprint
}

fn fill_uplink(table: &mut dyn TableLike, entry: &phux_config::UplinkConfigEntry) {
    table.insert("name", value(&entry.name));
    table.insert("hub", value(&entry.hub));
    toml_registry::set_or_remove(table, "server-name", entry.server_name.as_ref());
    table.insert("ca-fingerprint", value(&entry.ca_fingerprint));
    table.insert(
        "client-cert",
        value(entry.client_cert.display().to_string()),
    );
    table.insert("client-key", value(entry.client_key.display().to_string()));
    table.insert("enabled", value(entry.enabled));
    // A v0.114 `mail-only = true` left in place fights a new `link`.
    table.remove("mail-only");
    if entry.link.is_full() {
        table.remove("link");
    } else if entry.link == phux_config::UplinkLink::MailOnly {
        // One release still writes the v0.114 key, so a rollback loads it.
        table.remove("link");
        table.insert("mail-only", value(true));
    } else {
        table.insert("link", value(entry.link.as_str()));
    }
}

fn report_joined(joined: &Joined, reload: &HubReload, json: bool) -> ExitCode {
    let entry = &joined.entry;
    if json {
        let doc = serde_json::json!({
            "schema_version": 1,
            "satellite": entry.name,
            "hub": entry.hub,
            "credential_id": joined.credential,
            "client_cert": entry.client_cert,
            "client_key": entry.client_key,
            "link": entry.link.as_str(),
            "server_reload": reload.as_json_str(),
        });
        return crate::output::json(&doc);
    }
    outln!(
        "Joined the hub at {} as satellite {} (credential {}).",
        entry.hub,
        quoted(&entry.name),
        joined.credential
    );
    outln!("  identity: {}", entry.client_cert.display());
    match entry.link {
        UplinkLink::MailOnly => {
            outln!(
                "  mail only: `phux mail` and `phux claim` here use the hub's store; the hub \
                 reaches no terminal here"
            );
            return ExitCode::SUCCESS;
        }
        UplinkLink::ShareOnly => {
            outln!(
                "  share only: this machine reaches the hub's share channel; the server does \
                 not dial the hub, so the hub reaches no terminal here"
            );
            return ExitCode::SUCCESS;
        }
        UplinkLink::Full => {}
    }
    outln!(
        "  {}",
        match reload {
            HubReload::Signalled => "the running server is dialing the hub now".to_owned(),
            HubReload::NoServer => "no server is running here; start one (`phux server`, or \
                 `phux service install`) and it dials the hub"
                .to_owned(),
            HubReload::Failed(reason) => format!(
                "could not signal the running server ({reason}); run `phux config reload` or \
                 restart it"
            ),
        }
    );
    ExitCode::SUCCESS
}

fn rfc3339(seconds: i64) -> String {
    jiff::Timestamp::from_second(seconds)
        .ok()
        .map_or_else(|| format!("unix {seconds}"), |stamp| format!("{stamp:.0}"))
}
