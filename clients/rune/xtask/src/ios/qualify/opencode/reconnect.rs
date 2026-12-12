//! The relaunched app's pass: the saved identity alone reopens both the
//! launched and pre-created agents, and the original's earlier turn is still
//! there. Its receipt budget is separate from the primary journey's.

use std::fs;

use anyhow::{Context as _, Result, bail};
use serde_json::Value;

use super::PROMPT;
use super::receipts::validate_opencode_resume;
use crate::ios::qualify::lane::{Lane, remove};
use crate::ios::qualify::reports::SESSION;

/// The relaunched app's receipt budget. It never changes the primary
/// journey's strict 90s receipt wait.
const RECONNECT_BUDGET_SECS: f64 = 90.0;
/// Relaunch with no pairing document, no ticket and no raw input: only the
/// saved identity and the exact agents to reopen.
const fn reconnect_launch<'a>(
    udid: &'a str,
    bundle: &'a str,
    original: &'a str,
    launched: &'a str,
) -> [&'a str; 12] {
    [
        "launch",
        udid,
        bundle,
        "--qualification-resume",
        "--qualification-session",
        SESSION,
        "--qualification-opencode-resume",
        original,
        "--qualification-opencode-launched",
        launched,
        "--qualification-opencode-resume-prompt",
        PROMPT,
    ]
}

impl Lane {
    /// Relaunch with no ticket: the saved identity, the same server, and the
    /// exact original and launched agents must all come back.
    pub(in crate::ios::qualify) fn run_opencode_reconnect(
        &mut self,
        receipt: &Value,
    ) -> Result<Value> {
        let original = self.fixture()?.agent.clone();
        let launched = receipt
            .get("launched_agent")
            .and_then(Value::as_str)
            .context("the retained receipt has no launched agent")?
            .to_owned();
        // Seal the first process before termination, then keep its trace;
        // the relaunched process owns the resume- trace.
        self.finish_connection_diagnostics()?;
        let (udid, bundle) = (self.owned()?, self.bundle_id.clone());
        self.simctl_with(&["terminate", &udid, &bundle], 60, 1)?;
        self.preserve_connection_diagnostics(Some(&[""]), true)?;
        let documents = self
            .documents
            .clone()
            .context("app container not resolved before launch")?;
        remove(&documents.join("rune-opencode-resume.json"))?;
        // A restart failure before any frame must not read the first pass's
        // completed stage as its own.
        remove(&documents.join("rune-opencode-stage.json"))?;
        self.diagnostic_prefixes.push("resume-");
        let launch = reconnect_launch(&udid, &bundle, &original, &launched);
        let launched_output = self.simctl_with(&launch, 120, 1)?;
        let pid = self
            .launched_pid(&launched_output)
            .context("simulator did not report the relaunched app PID")?;
        self.diagnostic_pid = Some(pid);
        let resume = self.wait_for_opencode_resume(pid)?;
        validate_opencode_resume(&resume, &original, &launched, PROMPT)?;
        self.require_alive(pid)?;
        self.screenshot("ios-opencode-resume.png")?;
        Ok(resume)
    }

    /// The relaunched app's one receipt, bounded independently of the first.
    fn wait_for_opencode_resume(&mut self, pid: u32) -> Result<Value> {
        let documents = self
            .documents
            .clone()
            .context("app container not resolved")?;
        let source = documents.join("rune-opencode-resume.json");
        let deadline = self.host.clock.now() + RECONNECT_BUDGET_SECS;
        while !source.is_file() {
            self.require_alive(pid)?;
            if self.host.clock.now() >= deadline {
                let stage = self.retain_opencode_stage(&documents);
                bail!("native OpenCode reconnect wrote no receipt{stage}");
            }
            self.host.clock.sleep(0.5);
        }
        let receipt: Value = serde_json::from_slice(&fs::read(&source)?)?;
        fs::copy(&source, self.out.join("rune-opencode-resume.json"))?;
        if let Some(message) = receipt["error"].as_str() {
            let stage = self.retain_opencode_stage(&documents);
            bail!("native OpenCode reconnect failed: {message}{stage}");
        }
        Ok(receipt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnect_relaunch_uses_only_the_saved_identity_and_exact_agents() {
        let argv = reconnect_launch("UDID", "sh.phux.rune.ios", "@3", "@4");
        assert_eq!(
            argv,
            [
                "launch",
                "UDID",
                "sh.phux.rune.ios",
                "--qualification-resume",
                "--qualification-session",
                SESSION,
                "--qualification-opencode-resume",
                "@3",
                "--qualification-opencode-launched",
                "@4",
                "--qualification-opencode-resume-prompt",
                PROMPT,
            ]
        );
        for absent in [
            "--qualification-configuration",
            "--qualification-input",
            "--qualification-marker",
        ] {
            assert!(!argv.contains(&absent), "{absent}");
        }
    }
}
