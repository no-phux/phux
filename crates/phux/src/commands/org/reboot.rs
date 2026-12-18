//! A read-only rehearsal. Admission belongs to the server. In particular, a
//! shell recipe says nothing about the foreground job the user started in it.
use super::{
    Connection, KeyNames, OrgInventory, PathBuf, Refusal, ResourceRecord, codes, records, run_on,
};
use crate::commands::service::supervision::automatic_start;
use phux_protocol::ResourceKind;
use phux_protocol::wire::frame::{
    ExecState, REBOOT_PLAN_KEY, RebootAction, RebootPlan, Scope, SessionLifetime,
};

#[cfg(test)]
mod tests;
use std::process::ExitCode;

pub(crate) fn run_reboot_check(json: bool, socket: Option<PathBuf>) -> ExitCode {
    let path = socket.unwrap_or_else(phux_config::socket::default_socket_path);
    let supervised = automatic_start(&path);
    run_on(Some(path), "doctor", json, async |conn| {
        let inventory = records(conn, "doctor").await?;
        let plan = fetch(conn).await?;
        let report = inspect(conn, &inventory, &plan, supervised).await;
        Ok(report.print(json))
    })
}

async fn fetch(conn: &mut Connection) -> Result<RebootPlan, Refusal> {
    let reply = conn
        .request_metadata(0x7579, Scope::Global, REBOOT_PLAN_KEY.to_owned())
        .await
        .map_err(|err| Refusal::org("doctor", &super::OrgError::Attach(err)))?;
    let (answer, _) = reply.into_parts();
    answer
        .ok()
        .flatten()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or_else(|| {
            Refusal::new(
                codes::UNSUPPORTED_SERVER,
                "cannot verify reboot readiness: no valid server plan",
                "check `phux status` and update both client and server",
                1,
            )
        })
}

#[derive(serde::Serialize)]
struct Pane {
    key: String,
    terminal: Option<String>,
    action: Option<RebootAction>,
    issue: Option<&'static str>,
}

#[derive(serde::Serialize)]
struct Startup {
    supervised: bool,
    policy_current: bool,
    on_start: bool,
}

impl Startup {
    const fn automatic(&self) -> bool {
        self.supervised && self.policy_current && self.on_start
    }
}

#[derive(serde::Serialize)]
struct Report {
    schema_version: u8,
    ready: bool,
    sessions: usize,
    #[serde(flatten)]
    startup: Startup,
    program_resume: bool,
    scrollback: u32,
    panes: Vec<Pane>,
}

async fn inspect(
    conn: &mut Connection,
    inventory: &OrgInventory,
    plan: &RebootPlan,
    supervised: bool,
) -> Report {
    let names = KeyNames::of_inventory(inventory);
    let mut panes = Vec::new();
    for record in inventory.resources.iter().filter(|r| relevant(r)) {
        let entry = plan
            .panes
            .get(&record.key.to_string())
            .filter(|entry| entry.revision == record.revision.get());
        let action = entry.map(|e| e.action);
        let persistent = inventory
            .sessions
            .iter()
            .any(|s| s.key == record.session && s.lifetime == SessionLifetime::Persistent);
        let issue = match policy_issue(record, persistent, action) {
            Some(reason) => Some(reason),
            None => foreground_issue(conn, record, action, entry.and_then(|e| e.owner_pid)).await,
        };
        panes.push(Pane {
            key: names.display(*record.key.as_bytes()),
            terminal: record
                .live
                .as_ref()
                .map(phux_client::selector::format_terminal_id),
            action,
            issue,
        });
    }
    let startup = Startup {
        supervised,
        policy_current: plan.policy_current,
        on_start: plan.on_start,
    };
    Report {
        schema_version: 1,
        ready: startup.automatic() && panes.iter().all(|p| p.issue.is_none()),
        sessions: inventory.sessions.len(),
        startup,
        program_resume: plan.program_resume,
        scrollback: plan.scrollback,
        panes,
    }
}

fn relevant(record: &ResourceRecord) -> bool {
    record.kind == ResourceKind::Terminal
        && (record.ended_by_restart()
            || !record.activation.is_some_and(|a| {
                matches!(
                    a.state,
                    ExecState::Completed | ExecState::Failed | ExecState::Abandoned
                )
            }))
}

fn policy_issue(
    record: &ResourceRecord,
    persistent: bool,
    action: Option<RebootAction>,
) -> Option<&'static str> {
    if !persistent {
        return Some("session is not persistent");
    }
    if record.activation.is_some_and(|a| a.persistence_pending) {
        return Some("state not yet durable; check again");
    }
    if !record.ended_by_restart()
        && record
            .activation
            .is_some_and(|a| a.state != ExecState::Running)
    {
        return Some("execution unresolved; inspect before restart");
    }
    match action {
        None => Some("missing or changed recipe; check again"),
        Some(RebootAction::Refused) => Some("not admitted; review the saved command"),
        Some(RebootAction::MissingDirectory) => Some("working directory unavailable"),
        Some(RebootAction::MissingExecutable) => Some("program unavailable on server PATH"),
        Some(RebootAction::Fresh) => Some("would start fresh; save the agent conversation"),
        _ => None,
    }
}

async fn foreground_issue(
    conn: &mut Connection,
    record: &ResourceRecord,
    action: Option<RebootAction>,
    owner: Option<i32>,
) -> Option<&'static str> {
    if record.activation.is_none() || record.ended_by_restart() {
        return None;
    }
    let unknown = Some("cannot verify the foreground job");
    let Some(id) = record.live.as_ref() else {
        return unknown;
    };
    let Ok(Some(process)) =
        phux_client::resource::show::terminal_process(conn, id, &mut Vec::new()).await
    else {
        return unknown;
    };
    coverage_issue(&process, action, owner)
}

fn coverage_issue(
    process: &phux_core::process::TerminalProcessState,
    action: Option<RebootAction>,
    owner: Option<i32>,
) -> Option<&'static str> {
    if action == Some(RebootAction::Shell) {
        return shell_issue(process);
    }
    let expected = match action {
        Some(RebootAction::Program) => owner,
        Some(RebootAction::Agent) => process.child.map(|c| c.pid),
        _ => None,
    };
    let foreground = process.foreground.as_ref().map(|fg| fg.pgid);
    if expected.is_some() && expected == foreground {
        return None;
    }
    Some("cannot match the foreground job to the saved recipe")
}

fn shell_issue(process: &phux_core::process::TerminalProcessState) -> Option<&'static str> {
    let unknown = Some("cannot verify the foreground job");
    let (Some(child), Some(fg)) = (&process.child, &process.foreground) else {
        return unknown;
    };
    // When run interactively inside a pane, the foreground job is this check.
    if u32::try_from(fg.pgid) == Ok(std::process::id()) {
        return None;
    }
    if child.pid == fg.pgid
        && fg
            .name
            .as_deref()
            .is_some_and(phux_client_core::pane_label::is_shell)
    {
        return None;
    }
    Some("only the shell returns; save or finish the foreground job")
}

impl Report {
    fn print(&self, json: bool) -> ExitCode {
        if json {
            let code = crate::output::json(self);
            if code != ExitCode::SUCCESS {
                return code;
            }
        } else {
            self.render();
        }
        if self.ready {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        }
    }

    fn render(&self) {
        let verdict = if self.ready { "READY" } else { "NOT READY" };
        outln!(
            "Reboot recovery: {verdict} — {} sessions, {} panes",
            self.sessions,
            self.panes.len()
        );
        if !self.startup.supervised {
            outln!("  ! Automatic server startup not verified: phux service status");
        }
        if !self.startup.policy_current {
            outln!("  ! Saved restore policy changed or unreadable: run phux config check");
        }
        if !self.startup.on_start {
            outln!("  ! Automatic restore disabled: check [restore] on-start");
        }
        let protocol = if self.program_resume { "on" } else { "off" };
        outln!(
            "  OSC 7577 {protocol} · scrollback limit {} lines",
            self.scrollback
        );
        for pane in &self.panes {
            let id = pane.terminal.as_deref().unwrap_or("-");
            let action = match (pane.issue, pane.action) {
                (Some(issue), _) => format!("! {issue}"),
                (_, Some(RebootAction::Agent)) => "resume agent conversation".to_owned(),
                (_, Some(RebootAction::Program)) => "resume program (OSC 7577)".to_owned(),
                (_, Some(RebootAction::Legacy)) => "resume program (OSC 7501)".to_owned(),
                _ => "shell".to_owned(),
            };
            outln!("  {id:<7} {}  {action}", pane.key);
        }
        outln!(
            "Local pane recipes only. Save work and verify disk unlock and login access separately."
        );
    }
}
