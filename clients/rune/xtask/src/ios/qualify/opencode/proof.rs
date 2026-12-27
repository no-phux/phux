//! The app-facing half of the journey: launch the native probe, capture the
//! service's own events and receipts, and prove the answer and the untouched
//! parent PTY.

use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail, ensure};
use serde_json::{Value, json};

use super::events::Capture;
use super::failure::Expired;
use super::model::QUESTION_CALL;
use super::{
    PROMPT, PTY_CONTROL, QUESTION_OPTION, QUESTION_PROMPT, QUESTION_REPLY, STOP_PROMPT,
    service_password,
};
use crate::ios::qualify::diagnostics::topology_applied;
use crate::ios::qualify::lane::{Lane, text};
use crate::ios::qualify::reports::OPENCODE_MARKER;

impl Lane {
    /// Launch the installed simulator app with the lab on and the journey
    /// arguments, capture the service's event stream from before the actor
    /// starts, and wait for its independent receipt.
    pub(crate) fn run_opencode_app(
        &mut self,
        configuration: &Value,
    ) -> Result<(Value, Vec<Value>)> {
        let agent = self.fixture()?.agent.clone();
        let password = service_password(&self.fixture()?.service_json)?;
        let url = self.fixture()?.service_url.clone();
        let capture = Capture::start(&url, &password)?;
        let pid = self.launch_opencode(configuration, &agent, PROMPT, QUESTION_PROMPT)?;
        let receipt = self.wait_for_opencode_receipt(pid);
        let (events, event_status) = capture.finish_with_status();
        // Save the independently captured service events even if the app
        // never writes a receipt. Keep the app failure as the primary error.
        let event_log = fs::write(
            self.out.join("opencode-events.json"),
            serde_json::to_string_pretty(&events)? + "\n",
        );
        // Diagnostic only: its own write can never fail or replace the run.
        if let Ok(status) = serde_json::to_string_pretty(&event_status) {
            let _ = fs::write(self.out.join("opencode-events.status.json"), status + "\n");
        }
        let receipt = receipt?;
        event_log?;
        self.screenshot("ios-opencode.png")?;
        self.require_alive(pid)?;
        Ok((receipt, events))
    }

    /// Wait for the app's receipt. The journey budget starts when the app's
    /// connection trace first shows an applied topology, so a slow host's
    /// redials do not eat it; an overall cap still fails an app that never
    /// connects.
    pub(in crate::ios::qualify) fn wait_for_opencode_receipt(&mut self, pid: u32) -> Result<Value> {
        let documents = self
            .documents
            .clone()
            .context("app container not resolved")?;
        let source = documents.join("rune-opencode.json");
        let trace = documents.join("rune-connection-diagnostics.jsonl");
        let started = self.host.clock.now();
        let started_unix_ms = self.host.clock.wall_unix_ms();
        let mut connected: Option<(f64, i64)> = None;
        while !source.is_file() {
            if connected.is_none() && fs::read(&trace).is_ok_and(|data| topology_applied(&data)) {
                connected = Some((self.host.clock.now(), self.host.clock.wall_unix_ms()));
            }
            let wait = (started, started_unix_ms, connected.map(|(_, wall)| wall));
            if let Err(error) = self.require_alive(pid) {
                let outcome = super::failure::Outcome::LivenessCheckFailed;
                self.finish_opencode_wait(wait, outcome);
                return Err(error);
            }
            let now = self.host.clock.now();
            if let Some(expired) = Expired::at(started, connected.map(|(at, _)| at), now) {
                let stage = self.retain_opencode_stage(&documents);
                self.finish_opencode_wait(wait, super::failure::Outcome::Timeout);
                let reason = expired.reason();
                bail!("native OpenCode journey wrote no receipt: {reason}{stage}");
            }
            self.host.clock.sleep(0.5);
        }
        let wait = (started, started_unix_ms, connected.map(|(_, wall)| wall));
        self.finish_opencode_wait(wait, super::failure::Outcome::ReceiptReceived);
        let receipt: Value = serde_json::from_slice(&fs::read(&source)?)?;
        fs::copy(&source, self.out.join("rune-opencode.json"))?;
        if let Some(message) = receipt["error"].as_str() {
            let stage = self.retain_opencode_stage(&documents);
            self.finish_opencode_wait(wait, super::failure::Outcome::AppError);
            bail!("native OpenCode journey failed: {message}{stage}");
        }
        Ok(receipt)
    }

    /// Keep the monotonic elapsed time and the outcome of the one receipt
    /// wait: its monotonic and wall starts, and when the app connected.
    fn finish_opencode_wait(
        &mut self,
        (started, started_unix_ms, connected): (f64, i64, Option<i64>),
        outcome: super::failure::Outcome,
    ) {
        let elapsed = self.host.clock.now() - started;
        let ended_unix_ms = self.host.clock.wall_unix_ms();
        let wait = super::failure::Wait::new(started_unix_ms, ended_unix_ms, elapsed, outcome);
        self.opencode_receipt_wait = Some(wait.connected(connected));
    }

    /// A sanitized last stage the app wrote, for a timeout's diagnosis only.
    pub(super) fn retain_opencode_stage(&self, documents: &Path) -> String {
        let stage = documents.join("rune-opencode-stage.json");
        let Ok(bytes) = fs::read(&stage) else {
            return String::new();
        };
        let _ = fs::write(self.out.join("rune-opencode-stage.json"), &bytes);
        let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
            return String::new();
        };
        let name = value["stage"].as_str().unwrap_or("unknown");
        let frames = value["frames"].as_u64().unwrap_or(0);
        let first_send = value["first_send_unix_ms"]
            .as_u64()
            .map_or_else(String::new, |ts| format!("; first_send_unix_ms={ts}"));
        format!("; last app stage {name} after {frames} frames{first_send}")
    }

    /// The independent journey pipeline. The terminal lane is untouched; the
    /// parent pane is an ordinary capture process.
    pub(crate) fn opencode_pipeline(&mut self) -> Result<()> {
        // OpenCode's first request sets up its state. Beside a simulator that
        // has just booted it has taken more than its 30 seconds.
        self.start_opencode()?;
        self.create_opencode_session()?;
        // Boot before pairing or staging the live service's readiness proof.
        self.create_simulator()?;
        let configuration = self.start_server()?;
        self.bind_parent_sink()?;
        let readiness = self.stage_opencode_readiness()?;
        let before = self.parent_input()?;
        let (mut receipt, events) = self.run_opencode_app(&configuration)?;
        self.bind_opencode_launch(&mut receipt)?;
        let resumed = self.run_opencode_reconnect(&receipt)?;
        let readiness = super::readiness::readiness_evidence(&readiness, &receipt, &events)?;
        let after = self.parent_input()?;
        ensure!(after == before, "the app wrote bytes to the parent PTY");
        for marker in [PROMPT, QUESTION_PROMPT, STOP_PROMPT] {
            ensure!(
                !after
                    .windows(marker.len())
                    .any(|window| window == marker.as_bytes()),
                "an OpenCode prompt marker reached the parent PTY"
            );
        }
        self.parent_positive_control(&after)?;
        let form = self.verify_question(&events)?;
        let calls = self.wait_for_journey_calls()?;
        let fixture = self.fixture()?;
        let launch = json!({
            "agent": receipt["launched_agent"], "parent": receipt["launched_parent"],
            "native_id": receipt["launched_native_id"], "provider": receipt["launched_provider"],
        });
        let evidence = json!({
            "schema": 1, "journey": "opencode", "transport": format!("paired-{}", self.transport),
            "agent": fixture.agent, "native_id": fixture.native,
            "opencode_version": super::VERSION, "service_url": fixture.service_url,
            "service_pid": fixture.service_pid,
            "readiness": readiness,
            "prompt": PROMPT, "question_prompt": QUESTION_PROMPT,
            "question_reply": QUESTION_REPLY, "stop_prompt": STOP_PROMPT,
            "receipt": receipt, "launch": launch, "resumed_receipt": resumed,
            "stub_calls": calls, "question": form,
            "parent_terminal": fixture.terminal,
            "parent_input_before_bytes": before.len(),
            "parent_input_after_bytes": after.len(),
            "parent_input_control": PTY_CONTROL,
            "input_proof": "UIKit inserts text into the labelled field; the raw parent pane received no prompt bytes and logged the later control",
        });
        fs::write(
            self.out.join("opencode-evidence.json"),
            serde_json::to_string_pretty(&evidence)? + "\n",
        )?;
        Ok(())
    }

    /// The model is owned by the qualifier and receives only fixture text.
    /// Even without an app receipt, keep what reached it for diagnosis. A
    /// poisoned call log is left absent rather than reported as an empty one.
    pub(in crate::ios::qualify) fn retain_model_failure(&self) {
        let Ok(fixture) = self.fixture() else { return };
        let Ok(calls) = fixture.calls_checked() else {
            return;
        };
        if let Ok(bytes) = serde_json::to_vec_pretty(&calls) {
            let _ = fs::write(self.out.join("opencode-model-failure.json"), bytes);
        }
    }

    /// The parent pane's raw stdin log, read without touching the pane.
    fn parent_input(&self) -> Result<Vec<u8>> {
        let path = self.scratch.join("parent.input");
        fs::read(&path).with_context(|| format!("no parent input log at {}", path.display()))
    }

    /// A distinct literal typed into the same pane after the journey: the
    /// positive control that proves this log carries real input.
    fn parent_positive_control(&mut self, before: &[u8]) -> Result<()> {
        let terminal = self.fixture()?.terminal.clone();
        let env = self.fixture()?.env.clone();
        let work = self.scratch.join("work");
        let phux = text(&self.phux);
        let socket = text(&self.scratch.join("s"));
        super::run_in(
            self,
            &[
                phux,
                "--socket".into(),
                socket,
                "send-keys".into(),
                terminal,
                PTY_CONTROL.into(),
            ],
            &env,
            &work,
            30,
        )?;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let bytes = self.parent_input()?;
            if bytes.len() > before.len() && bytes.ends_with(PTY_CONTROL.as_bytes()) {
                return Ok(());
            }
            ensure!(
                Instant::now() < deadline,
                "the parent PTY missed the positive control"
            );
            self.host.clock.sleep(0.1);
        }
    }

    /// The loopback model's completed question turn, recorded through the
    /// real service: one tool call, then one Cedar answer and a final reply.
    fn wait_for_journey_calls(&self) -> Result<Vec<super::Call>> {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let calls = self.fixture()?.calls();
            let answered = calls
                .iter()
                .any(|call| call.question && call.answer.as_deref() == Some(QUESTION_OPTION));
            if answered {
                return Ok(calls);
            }
            ensure!(
                Instant::now() < deadline,
                "the loopback model never received the question answer"
            );
            thread::sleep(Duration::from_millis(100));
        }
    }

    /// The form id the real service created, the single reply it recorded, the
    /// answered state it now reports, and the tool metadata's exact answer.
    fn verify_question(&mut self, events: &[Value]) -> Result<Value> {
        let native = self.fixture()?.native.clone();
        let created: Vec<&Value> = events
            .iter()
            .filter(|event| {
                event["type"].as_str() == Some("form.created")
                    && event["data"]["form"]["sessionID"].as_str() == Some(&native)
            })
            .collect();
        ensure!(
            created.len() == 1,
            "the service created {} forms for the journey, not one",
            created.len()
        );
        let form = &created[0]["data"]["form"];
        let id = form["id"]
            .as_str()
            .filter(|id| id.starts_with("frm_"))
            .context("the service created a form with no id")?;
        let fields = form["fields"]
            .as_array()
            .context("the form has no fields")?;
        let question_text = fields
            .first()
            .and_then(|field| field["description"].as_str());
        ensure!(
            question_text == Some(super::QUESTION_TEXT),
            "the form does not ask the expected question"
        );
        ensure!(
            fields[0]["title"].as_str() == Some(super::QUESTION_HEADER),
            "the form does not carry the expected header"
        );
        let options = fields[0]["options"]
            .as_array()
            .context("the form has no options")?;
        ensure!(
            options
                .iter()
                .any(|option| option["value"].as_str() == Some(QUESTION_OPTION)),
            "the form does not offer Cedar"
        );
        let replied: Vec<&Value> = events
            .iter()
            .filter(|event| {
                event["type"].as_str() == Some("form.replied")
                    && event["data"]["id"].as_str() == Some(id)
            })
            .collect();
        ensure!(
            replied.len() == 1,
            "the service recorded {} replies for the one form",
            replied.len()
        );
        let answer = json!({"q0": [QUESTION_OPTION]});
        ensure!(
            replied[0]["data"]["answer"] == answer,
            "the recorded reply is not Cedar"
        );

        let (env, bin, work) = self.opencode_parts()?;
        let state = super::run_in(
            self,
            &[
                text(&bin),
                "api".into(),
                "GET".into(),
                format!("/api/session/{native}/form/{id}"),
            ],
            &env,
            &work,
            30,
        )?;
        let state: Value = serde_json::from_str(&state).context("form state JSON")?;
        ensure!(
            state["data"]["state"]["status"].as_str() == Some("answered"),
            "the service does not report the form answered"
        );
        ensure!(
            state["data"]["state"]["answer"] == answer,
            "the service's answered form does not hold Cedar"
        );

        let persisted = self.wait_message_proof(&native)?;
        Ok(json!({
            "form_id": id, "answer": answer,
            "state": "answered", "replied_events": 1,
            "tool_call_id": QUESTION_CALL, "final": QUESTION_REPLY,
            "session": native, "persisted": persisted,
        }))
    }

    /// The messages the service persisted, retried because Stop's interrupted
    /// turn may land just after the app writes its receipt.
    fn wait_message_proof(&mut self, native: &str) -> Result<Value> {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match self.message_proof(native) {
                Ok(proof) => return Ok(proof),
                Err(_) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(100));
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// Exactly one persisted marker per submitted prompt, the exact echo and
    /// answered reply, the tool record's Cedar, and Stop's interrupted turn.
    fn message_proof(&mut self, native: &str) -> Result<Value> {
        let (env, bin, work) = self.opencode_parts()?;
        let messages = super::run_in(
            self,
            &[
                text(&bin),
                "api".into(),
                "GET".into(),
                format!("/api/session/{native}/message?limit=20&order=desc"),
            ],
            &env,
            &work,
            30,
        )?;
        let messages: Value = serde_json::from_str(&messages).context("session messages JSON")?;
        let messages = messages["data"]
            .as_array()
            .context("the session has no message list")?;
        let tool = messages
            .iter()
            .filter_map(|message| message["content"].as_array())
            .flatten()
            .find(|content| {
                content["type"].as_str() == Some("tool")
                    && content["id"].as_str() == Some(QUESTION_CALL)
            })
            .context("the session has no question tool record")?;
        ensure!(
            tool["state"]["metadata"]["answers"] == json!([[QUESTION_OPTION]]),
            "the tool record does not hold the exact Cedar answer"
        );

        // Each submitted prompt is persisted once, and the model's two
        // replies are the exact texts this lane asked for.
        for marker in [PROMPT, QUESTION_PROMPT, STOP_PROMPT] {
            let count = messages
                .iter()
                .filter(|message| {
                    message["type"].as_str() == Some("user")
                        && message["text"].as_str() == Some(marker)
                })
                .count();
            ensure!(
                count == 1,
                "the service persisted {count} user markers for {marker}, not one"
            );
        }
        let echo = format!("{OPENCODE_MARKER} {PROMPT}");
        for (label, text) in [("echo", echo.as_str()), ("question reply", QUESTION_REPLY)] {
            let count = messages
                .iter()
                .filter(|message| {
                    message["type"].as_str() == Some("assistant")
                        && message["content"].as_array().is_some_and(|content| {
                            content
                                .iter()
                                .any(|part| part["text"].as_str() == Some(text))
                        })
                })
                .count();
            ensure!(
                count == 1,
                "the service persisted {count} {label} texts, not one"
            );
        }
        let interrupted = messages
            .iter()
            .filter(|message| {
                message["type"].as_str() == Some("idle")
                    && message["outcome"].as_str() == Some("interrupted")
            })
            .count();
        ensure!(
            interrupted == 1,
            "the service recorded {interrupted} interrupted turns, not one"
        );
        Ok(json!({
            "prompt": 1, "question_prompt": 1, "stop_prompt": 1,
            "echo": 1, "question_reply": 1, "stop_outcome": "interrupted",
        }))
    }
}
