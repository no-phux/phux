//! The server's own account of an in-app launch: the scoped session
//! topology and the exact agent-session records the native evidence is joined
//! against. The app supplies only the Sessions rows it observed; the native id
//! and guardian parent come from these documents, never from a title.

use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail, ensure};
use serde_json::{Value, json};

use super::PROMPT;
use super::receipts::{BINDING_SOURCE, launched_rows, local_resource, validate_opencode};
use super::run_in;
use crate::ios::qualify::lane::{Lane, text};
use crate::ios::qualify::reports::{SESSION, require};

/// The launched agent's native session takes a moment to reach topology.
const LAUNCH_VISIBLE_SECS: u64 = 20;

/// The identity the app observed for the in-app launch, joined to the
/// server's own scoped listing and exact agent-session record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LaunchBinding {
    pub(crate) agent: String,
    pub(crate) parent: String,
    pub(crate) native_id: String,
    pub(crate) session_key: String,
}

/// The real CLI verb: `phux agent log AGENT --json` (there is no
/// `agent session log`).
fn agent_log_argv(phux: &str, socket: &str, agent: &str) -> Vec<String> {
    [phux, "--socket", socket, "agent", "log", agent, "--json"]
        .into_iter()
        .map(str::to_owned)
        .collect()
}

/// `phux ls --json SESSION`: the server's scoped topology for the exact
/// session the launch ran in.
fn session_listing_argv(phux: &str, socket: &str, session: &str) -> Vec<String> {
    [phux, "--socket", socket, "ls", "--json", session]
        .into_iter()
        .map(str::to_owned)
        .collect()
}

impl Lane {
    /// The server's exact record for one agent session, including its
    /// provider and native id.
    pub(super) fn agent_session_record(&mut self, agent: &str) -> Result<Value> {
        let (env, _, work) = self.opencode_parts()?;
        let phux = text(&self.phux);
        let socket = text(&self.scratch.join("s"));
        let argv = agent_log_argv(&phux, &socket, agent);
        let raw = run_in(self, &argv, &env, &work, 30)?;
        serde_json::from_str(&raw)
            .with_context(|| format!("invalid agent-session record for {agent}"))
    }

    /// The server's scoped topology for the exact session the launch ran in.
    pub(super) fn session_listing(&mut self, session: &str) -> Result<Value> {
        let (env, _, work) = self.opencode_parts()?;
        let phux = text(&self.phux);
        let socket = text(&self.scratch.join("s"));
        let argv = session_listing_argv(&phux, &socket, session);
        let raw = run_in(self, &argv, &env, &work, 30)?;
        serde_json::from_str(&raw).context("invalid session listing")
    }

    /// Join the resource the app observed to the server's scoped topology
    /// and exact agent record, then retain the binding in the receipt.
    pub(in crate::ios::qualify) fn bind_opencode_launch(
        &mut self,
        receipt: &mut Value,
    ) -> Result<()> {
        let fixture = self.fixture()?;
        let (original_agent, original_native, original_parent) = (
            fixture.agent.clone(),
            fixture.native.clone(),
            fixture.terminal.clone(),
        );
        let listing = self.session_listing(SESSION)?;
        let work = text(&crate::paths::resolve(&self.scratch.join("work")));
        let (launched, _) = launched_pair(&listing, receipt, &original_agent)?;
        let launched_log = self.wait_launched_record(&launched)?;
        let original_log = self.agent_session_record(&original_agent)?;
        let binding = validate_launch_binding(
            receipt,
            &LaunchDocuments {
                session: SESSION,
                original_agent: &original_agent,
                original_native: &original_native,
                original_parent: &original_parent,
                expected_cwd: &work,
                listing: &listing,
                original_log: &original_log,
                launched_log: &launched_log,
            },
        )?;
        enrich_launch(receipt, &binding);
        validate_opencode(
            receipt,
            &original_agent,
            &original_native,
            &original_parent,
            PROMPT,
        )?;
        fs::write(
            self.out.join("rune-opencode.json"),
            serde_json::to_string_pretty(receipt)? + "\n",
        )?;
        Ok(())
    }

    /// The server publishes the native id when the launched ACP host
    /// registers; the app's Live timeline is downstream of that answer.
    fn wait_launched_record(&mut self, agent: &str) -> Result<Value> {
        let deadline = Instant::now() + Duration::from_secs(LAUNCH_VISIBLE_SECS);
        loop {
            let log = self.agent_session_record(agent)?;
            let missing = log
                .get("native_id")
                .and_then(Value::as_str)
                .is_none_or(|id| !id.starts_with("ses_") || id.len() <= "ses_".len());
            if !missing {
                return Ok(log);
            }
            ensure!(
                Instant::now() < deadline,
                "the launched agent never published an OpenCode native session"
            );
            thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Write the server-verified binding into the app receipt. The launched
/// agent is the exact pane the app auto-opened, confirmed above.
pub(crate) fn enrich_launch(receipt: &mut Value, binding: &LaunchBinding) {
    receipt["launched_agent"] = binding.agent.clone().into();
    receipt["launched_parent"] = binding.parent.clone().into();
    receipt["launched_native_id"] = binding.native_id.clone().into();
    receipt["launched_provider"] = "opencode".into();
    receipt["binding"] = json!({
        "source": BINDING_SOURCE, "session": SESSION, "session_key": binding.session_key,
    });
}

fn scoped_session_key(listing: &Value, session: &str) -> Result<String> {
    let sessions = listing
        .get("sessions")
        .and_then(Value::as_array)
        .context("session listing has no sessions")?;
    let [row] = sessions.as_slice() else {
        bail!("session listing is not scoped to exactly one session");
    };
    ensure!(
        row.get("name").and_then(Value::as_str) == Some(session),
        "session listing names another session"
    );
    row.get("key")
        .and_then(Value::as_str)
        .filter(|key| !key.trim().is_empty())
        .map(str::to_owned)
        .context("session listing has no SessionKey")
}

fn resource<'a>(listing: &'a Value, id: &str) -> Option<&'a Value> {
    listing
        .get("resources")?
        .as_array()?
        .iter()
        .find(|row| row.get("id").and_then(Value::as_str) == Some(id))
}

fn live_kind(row: &Value, kind: &str, what: &str) -> Result<()> {
    ensure!(
        row.get("kind").and_then(Value::as_str) == Some(kind),
        "{what} is not a {kind}"
    );
    ensure!(
        row.get("lifecycle").and_then(Value::as_str) != Some("exited"),
        "{what} has exited"
    );
    Ok(())
}

/// The exact agent-session record's own fields; the server is the only
/// source of the native id and the launched guardian parent.
fn agent_record(log: &Value, agent: &str, parent: &str, what: &str) -> Result<String> {
    let named = json!({"resource": agent, "parent": parent, "provider": "opencode"});
    require(log, &named, what)?;
    ensure!(
        log.get("records").is_some_and(Value::is_array),
        "{what} has no event list"
    );
    log.get("native_id")
        .and_then(Value::as_str)
        .filter(|id| id.starts_with("ses_") && id.len() > "ses_".len())
        .map(str::to_owned)
        .with_context(|| format!("{what} has no OpenCode native id"))
}

/// The launched guardian's own pane row names the absolute directory the
/// launch ran in, as the server's scoped listing reports it.
fn require_pane_cwd(listing: &Value, session: &str, pane: &str, expected: &str) -> Result<()> {
    let expected_path = Path::new(expected);
    ensure!(
        expected_path.is_absolute(),
        "the launch directory {expected} is not absolute"
    );
    let expected = crate::paths::resolve(expected_path);
    let sessions = listing
        .get("sessions")
        .and_then(Value::as_array)
        .context("session listing has no sessions")?;
    let row = sessions
        .iter()
        .find(|row| row.get("name").and_then(Value::as_str) == Some(session))
        .context("session listing names another session")?;
    let panes = row
        .get("panes")
        .and_then(Value::as_array)
        .context("scoped session listing has no pane rows")?;
    let guardian = panes
        .iter()
        .find(|pane_row| pane_row.get("id").and_then(Value::as_str) == Some(pane))
        .with_context(|| format!("the launched guardian {pane} has no pane row"))?;
    let cwd = guardian
        .get("cwd")
        .and_then(Value::as_str)
        .filter(|cwd| !cwd.is_empty())
        .with_context(|| format!("the launched guardian {pane} reports no cwd"))?;
    let seen = Path::new(cwd);
    ensure!(
        seen.is_absolute(),
        "the launched guardian's cwd is not absolute"
    );
    ensure!(
        crate::paths::resolve(seen) == expected,
        "the launched guardian runs in {cwd}, expected the launch directory {}",
        expected.display()
    );
    Ok(())
}

/// The session lists the pre-created agent and the one launch, never a
/// duplicate or an unrelated agent.
fn exactly_launched_pair(listing: &Value, original: &str, launched: &str) -> Result<()> {
    let agents: Vec<&str> = listing
        .get("resources")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|row| row.get("kind").and_then(Value::as_str) == Some("agent_session"))
        .filter_map(|row| row.get("id").and_then(Value::as_str))
        .collect();
    let mut seen = agents.clone();
    seen.sort_unstable();
    seen.dedup();
    let mut expected = vec![original, launched];
    expected.sort_unstable();
    ensure!(
        seen.len() == agents.len() && seen == expected,
        "the session lists {} agent sessions, not the pre-created and launched pair",
        agents.len()
    );
    Ok(())
}

/// The server documents one launch is joined against: the pre-created
/// agent's known identity, its scoped session listing, and both exact
/// agent-session records.
pub(crate) struct LaunchDocuments<'a> {
    pub(crate) session: &'a str,
    pub(crate) original_agent: &'a str,
    pub(crate) original_native: &'a str,
    pub(crate) original_parent: &'a str,
    /// The absolute executing-host directory the launch was addressed to.
    pub(crate) expected_cwd: &'a str,
    pub(crate) listing: &'a Value,
    pub(crate) original_log: &'a Value,
    pub(crate) launched_log: &'a Value,
}

/// Join the identity the app observed to the server's own topology and
/// agent records; a title, a guessed id, a reused parent, or a second launch
/// cannot satisfy it.
pub(crate) fn validate_launch_binding(
    receipt: &Value,
    documents: &LaunchDocuments<'_>,
) -> Result<LaunchBinding> {
    let LaunchDocuments {
        session,
        original_agent,
        original_native,
        original_parent,
        expected_cwd,
        listing,
        original_log,
        launched_log,
    } = documents;
    ensure!(
        receipt.get("resumed_agent").and_then(Value::as_str) == Some(*original_agent),
        "the launch receipt did not resume the pre-created agent"
    );
    let session_key = scoped_session_key(listing, session)?;
    let (launched, parent) = launched_pair(listing, receipt, original_agent)?;
    ensure_observed(receipt, &launched, original_agent, original_parent)?;
    let row = resource(listing, &launched)
        .with_context(|| format!("the launched agent {launched} is absent from its session"))?;
    live_kind(row, "agent_session", "the launched agent")?;
    ensure!(
        local_resource(row.get("parent")) == Some(parent.as_str()),
        "the launched agent's parent is not the new guardian terminal"
    );
    ensure!(
        parent != *original_parent,
        "the launched agent reused the pre-created parent"
    );
    live_kind(
        resource(listing, &parent)
            .with_context(|| format!("the launched parent {parent} is absent from its session"))?,
        "terminal",
        "the launched parent",
    )?;
    require_pane_cwd(listing, session, &parent, expected_cwd)?;
    let original = resource(listing, original_agent)
        .context("the pre-created agent is absent from its session")?;
    live_kind(original, "agent_session", "the pre-created agent")?;
    ensure!(
        local_resource(original.get("parent")) == Some(*original_parent),
        "the pre-created agent's parent changed"
    );
    let native_id = agent_record(
        launched_log,
        &launched,
        &parent,
        "the launched agent's record",
    )?;
    ensure!(
        native_id != *original_native,
        "the launched agent reused the pre-created native session"
    );
    let seen = agent_record(
        original_log,
        original_agent,
        original_parent,
        "the pre-created agent's record",
    )?;
    ensure!(
        seen == *original_native,
        "the pre-created agent's native session changed"
    );
    exactly_launched_pair(listing, original_agent, &launched)?;
    Ok(LaunchBinding {
        agent: launched,
        parent,
        native_id,
        session_key,
    })
}

/// The app's painted panes must be the exact resources the server names:
/// the auto-opened pane is the new agent, the resumed pane is the original
/// agent, and the terminal is that agent's parent. The earlier turn must be
/// visible whole; a merely drawn off-screen copy is not success.
fn ensure_observed(
    receipt: &Value,
    launched: &str,
    original: &str,
    original_parent: &str,
) -> Result<()> {
    ensure!(
        local_resource(receipt.get("auto_opened_agent")) == Some(launched),
        "the app auto-opened a different pane than the launched agent"
    );
    ensure!(
        local_resource(receipt.get("resumed_pane")) == Some(original),
        "the app resumed a different pane than the pre-created agent"
    );
    ensure!(
        local_resource(receipt.get("mixed_terminal_pane")) == Some(original_parent),
        "the app opened a different terminal than the pre-created agent's parent"
    );
    ensure!(
        receipt.get("resumed_turn_visible") == Some(&Value::Bool(true)),
        "the resumed timeline's earlier turn was not visible whole"
    );
    ensure!(
        receipt
            .get("resumed_turn_drawn")
            .is_some_and(Value::is_boolean),
        "the resumed timeline's drawn-turn observation is not a boolean"
    );
    Ok(())
}

/// Which new Sessions row is the agent and which its guardian, as the
/// server's topology declares them. No row title is read.
pub(crate) fn launched_pair(
    listing: &Value,
    receipt: &Value,
    original: &str,
) -> Result<(String, String)> {
    let rows = launched_rows(receipt)?;
    ensure!(
        !rows.contains(&original),
        "the launch receipt counts the pre-created agent as a new row"
    );
    let mut agent = None;
    let mut terminal = None;
    for id in rows {
        let row = resource(listing, id)
            .with_context(|| format!("the new row {id} is absent from its session"))?;
        match row.get("kind").and_then(Value::as_str) {
            Some("agent_session") => {
                ensure!(agent.is_none(), "the launch added a second agent session");
                agent = Some(id.to_owned());
            }
            Some("terminal") => {
                ensure!(terminal.is_none(), "the launch added a second terminal");
                terminal = Some(id.to_owned());
            }
            _ => bail!("the new row {id} is not an agent session or terminal"),
        }
    }
    let agent = agent.context("the launch added no agent session")?;
    let terminal = terminal.context("the launch added no guardian terminal")?;
    Ok((agent, terminal))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_record_uses_the_real_agent_log_verb() {
        let argv = agent_log_argv("phux", "sock", "@4");
        assert_eq!(
            argv,
            ["phux", "--socket", "sock", "agent", "log", "@4", "--json",]
        );
        assert!(!argv.iter().any(|arg| arg == "session"));
    }

    #[test]
    fn the_scoped_listing_puts_json_before_the_session() {
        let argv = session_listing_argv("phux", "sock", SESSION);
        assert_eq!(argv, ["phux", "--socket", "sock", "ls", "--json", SESSION]);
    }
}
