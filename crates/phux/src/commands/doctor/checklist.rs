//! "What works here": what a user expects of this host, each with a verdict,
//! the reason in plain words, and the fix. Built from the doctor checks and
//! a few read-only probes; `phux doctor --json` carries it as `checklist`,
//! and the server answers `HOST_CHECKLIST` by running exactly that, so the
//! CLI and every client show the same list (`docs/troubleshooting.md`).

use std::path::Path;

use phux_config::socket::is_line_two;
use phux_protocol::wire::{ListenerDisabledReason, RemoteListenersReport};

use super::{Check, Status, cli_runtime, render};
use crate::commands::service::supervision::Supervision;
use crate::skill::setup::Integration;

/// Version of the `checklist` document. Adding an item or a field is not a
/// bump; renaming or removing one is.
pub(crate) const CHECKLIST_SCHEMA_VERSION: u32 = 1;

/// One item's verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Verdict {
    /// Works.
    Ok,
    /// Does not work; `reason` says why.
    Off,
    /// Not working yet, and will without help (a listener waiting to bind).
    Waiting,
    /// Could not be checked.
    Unknown,
}

impl Verdict {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Off => "off",
            Self::Waiting => "waiting",
            Self::Unknown => "unknown",
        }
    }
}

/// One line of the checklist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Item {
    id: &'static str,
    title: &'static str,
    verdict: Verdict,
    reason: String,
    /// What to run on this host, one command per line.
    fix_command: Option<String>,
    /// What a client can do in one tap instead (`enable_notifications`).
    fix_action: Option<&'static str>,
    /// The notifications item only: the device ids holding a push grant,
    /// so a phone can tell whether it is one of them.
    push_devices: Option<Vec<String>>,
}

impl Item {
    pub(super) fn new(
        id: &'static str,
        title: &'static str,
        verdict: Verdict,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            id,
            title,
            verdict,
            reason: reason.into(),
            fix_command: None,
            fix_action: None,
            push_devices: None,
        }
    }

    fn fix(mut self, command: impl Into<String>) -> Self {
        self.fix_command = Some(command.into());
        self
    }
}

/// Everything the checklist is built from, gathered once.
#[derive(Debug)]
pub(super) struct Inputs {
    pub(super) integrations: Result<Vec<Integration>, String>,
    pub(super) shim: Option<Check>,
    pub(super) skill: Option<Check>,
    pub(super) reachable: Option<Check>,
    /// `None` when no server answered.
    pub(super) server: Option<ServerInputs>,
    /// A 2.0 server answered. It is not asked what the items need.
    pub(super) is_two: bool,
    pub(super) supervision: Supervision,
}

/// What the running server said.
#[derive(Debug)]
pub(super) struct ServerInputs {
    pub(super) listeners: Option<RemoteListenersReport>,
    pub(super) push_devices: Option<Vec<String>>,
    pub(super) file_download: bool,
}

/// Probe the server on `socket_path`; `checks` is the doctor run's own.
pub(super) fn gather(socket_path: &Path, checks: &[Check]) -> Inputs {
    let find = |name: &str| checks.iter().find(|check| check.name == name).cloned();
    let server = socket_path
        .exists()
        .then(cli_runtime)
        .and_then(Result::ok)
        .and_then(|rt| {
            let facts = rt
                .block_on(phux_client::checklist::host_facts(socket_path))
                .ok()?;
            let listeners = rt
                .block_on(phux_client::state::get_state(socket_path))
                .ok()
                .and_then(|view| view.snapshot().listeners().cloned());
            Some(ServerInputs {
                listeners,
                push_devices: facts.push_devices,
                file_download: facts.file_download,
            })
        });
    Inputs {
        integrations: crate::skill::setup::agent_integrations(),
        shim: find("agent-shim"),
        skill: find("skill"),
        reachable: find("remote-reachable"),
        server,
        is_two: is_line_two(socket_path)
            && find("server").is_some_and(|check| check.status == Status::Pass),
        supervision: crate::commands::service::supervision::supervision(socket_path),
    }
}

/// A fix the machine policy refuses is dropped, and the reason says why,
/// so no item offers a command that refuses.
pub(super) fn respect_policy(
    items: &mut [Item],
    policy: &phux_config::machine_policy::MachinePolicy,
) {
    for item in items {
        if let Some(refusal) = item
            .fix_command
            .as_deref()
            .and_then(|fix| crate::commands::policy::refuses(policy, fix))
        {
            item.fix_command = None;
            item.reason = format!("{}; {refusal}", item.reason);
        }
    }
}

/// The checklist, in display order.
pub(super) fn items(inputs: &Inputs) -> Vec<Item> {
    vec![
        agent_status(&inputs.integrations, inputs.shim.as_ref()),
        of_server(notifications(inputs.server.as_ref()), inputs.is_two),
        of_server(
            remote_reach(inputs.server.as_ref(), inputs.reachable.as_ref()),
            inputs.is_two,
        ),
        of_server(file_transfer(inputs.server.as_ref()), inputs.is_two),
        restore(inputs.supervision, inputs.server.is_some() || inputs.is_two),
        skill(inputs.skill.as_ref()),
    ]
}

/// Only a server that was asked can be missing.
fn of_server(item: Item, is_two: bool) -> Item {
    if !is_two {
        return item;
    }
    let reason = "phux doctor cannot ask a 2.0 server for this yet";
    Item::new(item.id, item.title, Verdict::Unknown, reason)
}

const NO_SERVER: &str = "no server is running on this host";
const START_SERVER: &str = "phux server --ensure";

fn agent_status(integrations: &Result<Vec<Integration>, String>, shim: Option<&Check>) -> Item {
    const ID: &str = "agent_status";
    const TITLE: &str = "Agent status";
    let integrations = match integrations {
        Ok(integrations) => integrations,
        Err(err) => return Item::new(ID, TITLE, Verdict::Unknown, err.clone()),
    };
    if integrations.is_empty() {
        return Item::new(
            ID,
            TITLE,
            Verdict::Off,
            "no coding agent found on this host",
        );
    }
    let names = |want: Option<bool>| {
        integrations
            .iter()
            .filter(|i| i.installed == want)
            .map(|i| i.agent)
            .collect::<Vec<_>>()
    };
    let missing = names(Some(false));
    let mut fixes: Vec<&str> = integrations
        .iter()
        .filter(|i| i.installed == Some(false))
        .map(|i| i.install)
        .collect();
    let mut reasons = Vec::new();
    if !missing.is_empty() {
        reasons.push(format!("no agent integration for {}", missing.join(", ")));
    }
    if shim.is_some_and(|check| check.status == Status::Warn) {
        reasons.push("the claude-in-phux wrapper is out of date".to_owned());
        fixes.push("phux agent install-claude");
    }
    if !reasons.is_empty() {
        return Item::new(ID, TITLE, Verdict::Off, reasons.join("; ")).fix(fixes.join("\n"));
    }
    let installed = names(Some(true));
    let screen = names(None);
    let mut parts = Vec::new();
    if !installed.is_empty() {
        parts.push(format!(
            "reported by the {} integration",
            installed.join(", ")
        ));
    }
    if !screen.is_empty() {
        parts.push(format!(
            "{} read from the screen (no integration exists yet)",
            screen.join(", ")
        ));
    }
    Item::new(ID, TITLE, Verdict::Ok, parts.join("; "))
}

fn notifications(server: Option<&ServerInputs>) -> Item {
    const ID: &str = "notifications";
    const TITLE: &str = "Asks and notifications";
    let Some(server) = server else {
        return Item::new(ID, TITLE, Verdict::Unknown, NO_SERVER).fix(START_SERVER);
    };
    let Some(devices) = server.push_devices.clone() else {
        return Item::new(
            ID,
            TITLE,
            Verdict::Unknown,
            "the server would not list which phones it notifies",
        );
    };
    let item = match devices.len() {
        0 => Item {
            fix_action: Some("enable_notifications"),
            ..Item::new(
                ID,
                TITLE,
                Verdict::Off,
                "no phone has turned on notifications for this host",
            )
        },
        1 => Item::new(
            ID,
            TITLE,
            Verdict::Ok,
            "1 phone gets notifications from this host",
        ),
        n => Item::new(
            ID,
            TITLE,
            Verdict::Ok,
            format!("{n} phones get notifications from this host"),
        ),
    };
    Item {
        push_devices: Some(devices),
        ..item
    }
}

fn remote_reach(server: Option<&ServerInputs>, reachable: Option<&Check>) -> Item {
    const ID: &str = "remote_reach";
    const TITLE: &str = "Remote reach";
    let Some(server) = server else {
        return Item::new(ID, TITLE, Verdict::Unknown, NO_SERVER).fix(START_SERVER);
    };
    let Some(report) = server
        .listeners
        .as_ref()
        .filter(|r| !r.listeners.is_empty())
    else {
        return Item::new(
            ID,
            TITLE,
            Verdict::Off,
            "no remote listener, so only this machine can reach it",
        )
        .fix("phux pair --enable");
    };
    let unhealthy: Vec<_> = report.unhealthy().collect();
    if !unhealthy.is_empty() {
        let mut verdict = Verdict::Waiting;
        let mut fix = None;
        let reasons: Vec<_> = unhealthy
            .iter()
            .map(|slot| {
                // A listener waiting for its address or retrying its bind
                // heals by itself (#2430, #2401).
                if slot.is_waiting_for_address() {
                    return format!(
                        "{} listener waiting for a private network address; it starts once one appears",
                        slot.transport
                    );
                }
                if let Some(error) = &slot.waiting {
                    if slot.transport == phux_protocol::wire::RemoteListenerTransport::Relay {
                        let relay = slot.addr.as_deref().unwrap_or("?");
                        return format!("relay {relay} not connected, redialing: {error}");
                    }
                    return format!(
                        "{} listener waiting to bind: {}",
                        slot.transport,
                        bind_words(error)
                    );
                }
                verdict = Verdict::Off;
                let (words, command) = slot.disabled_reason.map_or(
                    ("the reason is unknown", Some("phux upgrade")),
                    listener_words,
                );
                fix = fix.or(command);
                format!("{} listener not bound: {words}", slot.transport)
            })
            .collect();
        let item = Item::new(ID, TITLE, verdict, reasons.join("; "));
        return match fix {
            Some(command) => item.fix(command),
            None => item,
        };
    }
    if let Some(check) = reachable.filter(|check| check.status == Status::Fail) {
        return Item::new(ID, TITLE, Verdict::Off, check.detail.clone());
    }
    Item::new(ID, TITLE, Verdict::Ok, reach_words(report))
}

/// How the bound rows of `report` reach this server: `listening on quic
/// 0.0.0.0:8788`, `through relay relay.example:4433`, or both.
fn reach_words(report: &RemoteListenersReport) -> String {
    use phux_protocol::wire::RemoteListenerTransport;
    let (relays, listeners): (Vec<_>, Vec<_>) = report
        .listeners
        .iter()
        .filter(|slot| slot.bound)
        .partition(|slot| slot.transport == RemoteListenerTransport::Relay);
    let named = |slots: Vec<&phux_protocol::wire::RemoteListenerSlot>, relay: bool| {
        slots
            .iter()
            .map(|slot| match (&slot.addr, relay) {
                (Some(addr), true) => addr.clone(),
                (Some(addr), false) => format!("{} {addr}", slot.transport),
                (None, _) => slot.transport.to_string(),
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    match (listeners.is_empty(), relays.is_empty()) {
        (false, true) => format!("listening on {}", named(listeners, false)),
        (true, false) => format!("through relay {}", named(relays, true)),
        _ => format!(
            "listening on {}, and through relay {}",
            named(listeners, false),
            named(relays, true)
        ),
    }
}

/// A retried bind's error in plain words.
fn bind_words(error: &str) -> &str {
    if error.contains("assign requested address") || error.contains("not available") {
        "address not available yet"
    } else if error.contains("in use") {
        "the port is in use"
    } else {
        error
    }
}

/// A disabled listener in plain words, and the command that re-binds it.
/// `phux upgrade` re-binds with panes intact.
const fn listener_words(reason: ListenerDisabledReason) -> (&'static str, Option<&'static str>) {
    use ListenerDisabledReason as R;
    match reason {
        R::BindFailed => (
            "the address could not be bound; the server log says why",
            Some("phux upgrade"),
        ),
        R::NoOverlayAddress => (
            "no private network address was found; start your VPN",
            Some("phux upgrade"),
        ),
        R::OverlayGateClosed => (
            "listening on the private network is turned off (PHUX_NO_AUTO_LISTEN, or a non-default profile)",
            None,
        ),
        R::TlsSetupFailed => ("TLS setup failed", Some("phux upgrade")),
        R::CertProvisionFailed => ("the certificate could not be created", Some("phux upgrade")),
        R::TokenStoreLoadFailed => ("the credential store did not load", Some("phux upgrade")),
        R::PolicyModeRefused => (
            "[policy] mode admits no remote listener; set mode = \"paired\" in config.toml",
            Some("phux upgrade"),
        ),
        // A reason newer than this binary.
        _ => ("see the server log", Some("phux upgrade")),
    }
}

fn file_transfer(server: Option<&ServerInputs>) -> Item {
    const ID: &str = "file_transfer";
    const TITLE: &str = "File transfer";
    match server {
        None => Item::new(ID, TITLE, Verdict::Unknown, NO_SERVER).fix(START_SERVER),
        Some(server) if server.file_download => Item::new(
            ID,
            TITLE,
            Verdict::Ok,
            "files can be sent to this host and fetched from it",
        ),
        Some(_) => Item::new(
            ID,
            TITLE,
            Verdict::Off,
            "this host's server is too old to send files",
        )
        .fix("phux upgrade"),
    }
}

fn restore(supervision: Supervision, server_up: bool) -> Item {
    const ID: &str = "restore";
    const TITLE: &str = "Restore after restart";
    // A running server must be adopted, or the unit would fight it for the
    // socket.
    let install = if server_up {
        "phux service install --adopt"
    } else {
        "phux service install"
    };
    match supervision {
        Supervision::Unsupported => Item::new(
            ID,
            TITLE,
            Verdict::Unknown,
            "phux cannot install a service on this platform; run `phux server` under your own supervisor",
        ),
        Supervision::Unsupervised => Item::new(
            ID,
            TITLE,
            Verdict::Off,
            "server not supervised, sessions end at logout",
        )
        .fix(install),
        Supervision::Armed => Item::new(
            ID,
            TITLE,
            Verdict::Waiting,
            "supervision starts when this server next exits, or at the next login",
        ),
        Supervision::Stopped => Item::new(
            ID,
            TITLE,
            Verdict::Off,
            "a service is installed, but the init system is not running it",
        )
        .fix(install),
        Supervision::Running {
            manager,
            linger: false,
        } => Item::new(
            ID,
            TITLE,
            Verdict::Off,
            format!("supervised by {manager}, but sessions end at logout: lingering is off"),
        )
        .fix("loginctl enable-linger"),
        Supervision::Running { manager, .. } => Item::new(
            ID,
            TITLE,
            Verdict::Ok,
            format!("supervised by {manager}, so the server comes back after logout and reboot"),
        ),
    }
}

fn skill(check: Option<&Check>) -> Item {
    const ID: &str = "skill";
    const TITLE: &str = "Agent skill";
    let Some(check) = check else {
        return Item::new(ID, TITLE, Verdict::Unknown, "not checked");
    };
    // Not installed passes doctor with this hint; stale warns with it.
    if check
        .hint
        .as_deref()
        .is_some_and(|hint| hint.contains("phux skill setup"))
    {
        return Item::new(ID, TITLE, Verdict::Off, check.detail.clone()).fix("phux skill setup");
    }
    let verdict = if check.status == Status::Pass {
        Verdict::Ok
    } else {
        Verdict::Unknown
    };
    Item::new(ID, TITLE, verdict, check.detail.clone())
}

/// The `checklist` document.
pub(super) fn to_json(items: &[Item]) -> serde_json::Value {
    let rows: Vec<_> = items
        .iter()
        .map(|item| {
            let mut row = serde_json::json!({
                "id": item.id,
                "title": item.title,
                "status": item.verdict.as_str(),
                "reason": item.reason,
                "fix_command": item.fix_command,
                "fix_action": item.fix_action,
            });
            if item.id == "notifications" {
                row["push_devices"] =
                    serde_json::json!(item.push_devices.clone().unwrap_or_default());
            }
            row
        })
        .collect();
    serde_json::json!({ "schema_version": CHECKLIST_SCHEMA_VERSION, "items": rows })
}

/// The human section `phux doctor` ends with.
pub(super) fn render_human(items: &[Item], color: bool) -> Vec<crate::human::Row> {
    render_doc(&to_json(items), "What works here", color, &str::to_owned)
}

/// A `checklist` document as table rows under `heading`, each fix command
/// line shown through `fix`; a remote host's document reads the same as
/// ours.
pub(super) fn render_doc(
    doc: &serde_json::Value,
    heading: &str,
    color: bool,
    fix: &dyn Fn(&str) -> String,
) -> Vec<crate::human::Row> {
    let items = doc["items"].as_array().map_or(&[][..], Vec::as_slice);
    let rows: Vec<_> = items
        .iter()
        .map(|item| render::Row {
            mark: verdict_mark(item["status"].as_str()),
            name: text(item, "title"),
            detail: text(item, "reason"),
            label: "fix",
            notes: text(item, "fix_command").lines().map(fix).collect(),
        })
        .collect();
    let mut out = vec![
        crate::human::Row::line(""),
        crate::human::Row::line(heading),
    ];
    out.extend(render::rows(&rows, color));
    out
}

/// A checklist row's string field, empty when absent.
fn text<'a>(item: &'a serde_json::Value, key: &str) -> &'a str {
    item[key].as_str().unwrap_or_default()
}

/// A verdict's mark:a capability that is off is neutral, not a failure;
/// a verdict newer than this binary reads as unknown.
fn verdict_mark(status: Option<&str>) -> render::Mark {
    match status {
        Some("ok") => render::Mark::OK,
        Some("off") => render::Mark::OFF,
        Some("waiting") => render::Mark::WAITING,
        _ => render::Mark::UNKNOWN,
    }
}

#[cfg(test)]
mod tests;
