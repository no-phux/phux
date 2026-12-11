//! Read-only location and model readiness staging before the simulator boots.
//!
//! In `OpenCode` v2.5.1, `SessionPrompt.prepare` awaits `Plugin.awaitActivation`,
//! while GET handlers do not: a cold location returns HTTP 200 with empty
//! inventory while `PluginSupervisor` activates asynchronously and publishes
//! `plugin.updated` for that exact `location.directory`.
//!
//! Staging `GET /api/plugin` through the owned CLI for the session's exact
//! `location[directory]`, waiting on `/api/event` for that directory's
//! `plugin.updated`, and confirming active plugins plus the configured stub
//! model in `/api/model` moves cold boot out of the first measured Send with
//! zero prompt writes or retries.

use std::fs;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail, ensure};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};

use super::events::Capture;
use super::{MODEL, PROVIDER, run_in, service_password};
use crate::ios::qualify::lane::{Lane, text};

/// Bounded wait for cold location activation on a loaded hosted runner.
const READINESS_TIMEOUT: Duration = Duration::from_secs(60);
/// Bounded wait for `/api/event` to emit `server.connected`.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Proof that the owned service activated the journey's exact location and
/// exposed its configured loopback model before the simulator booted.
#[derive(Debug, Clone, serde::Serialize)]
pub(super) struct Readiness {
    pub(super) directory: String,
    pub(super) provider: String,
    pub(super) model: String,
    pub(super) initial_plugin_count: usize,
    pub(super) plugin_count: usize,
    pub(super) active_plugin_count: usize,
    pub(super) model_count: usize,
    pub(super) plugin_updated_seen: bool,
    pub(super) plugin_updated_unix_ms: Option<u64>,
    pub(super) started_unix_ms: u64,
    pub(super) ready_unix_ms: u64,
    pub(super) elapsed_ms: u64,
}

impl Lane {
    /// Stage exact-location plugin activation and model visibility through
    /// read-only CLI `GET` calls before booting the simulator.
    pub(super) fn stage_opencode_readiness(&mut self) -> Result<Readiness> {
        ensure!(
            self.fixture()?.calls().is_empty(),
            "loopback model received calls before readiness staging"
        );
        let (env, bin, work) = self.opencode_parts()?;
        let url = self.fixture()?.service_url.clone();
        let password = service_password(&self.fixture()?.service_json)?;
        let directory = text(&work);
        let capture = Capture::start(&url, &password)?;
        let result = stage_with_capture(
            &capture,
            &directory,
            PROVIDER,
            MODEL,
            READINESS_TIMEOUT,
            |route, secs| {
                let raw = run_in(
                    self,
                    &[text(&bin), "api".into(), "GET".into(), route.to_owned()],
                    &env,
                    &work,
                    secs,
                )?;
                serde_json::from_str(&raw).with_context(|| format!("invalid JSON from GET {route}"))
            },
        );
        let events = capture.finish();
        let events_written = fs::write(
            self.out.join("opencode-readiness-events.json"),
            serde_json::to_string_pretty(&events)? + "\n",
        );
        let readiness = result.map_err(|error| attach_event_summary(error, &events, &directory))?;
        events_written?;
        ensure!(
            self.fixture()?.calls().is_empty(),
            "read-only readiness staging unexpectedly invoked the loopback model"
        );
        fs::write(
            self.out.join("opencode-readiness.json"),
            serde_json::to_string_pretty(&json!({
                "readiness": readiness,
                "stub_calls_before_launch": 0,
            }))? + "\n",
        )?;
        Ok(readiness)
    }
}

/// Prove the app's first Send followed readiness and retain post-launch events.
pub(super) fn readiness_evidence(
    readiness: &Readiness,
    receipt: &Value,
    app_events: &[Value],
) -> Result<Value> {
    let first_send = receipt["first_send_unix_ms"]
        .as_u64()
        .filter(|ms| *ms > 0)
        .context("native OpenCode receipt has no valid first_send_unix_ms")?;
    let ready_to_first_send_ms = first_send
        .checked_sub(readiness.ready_unix_ms)
        .context("first Send preceded OpenCode readiness")?;
    let plugin_updated_to_first_send_ms = readiness
        .plugin_updated_unix_ms
        .map(|ms| {
            first_send
                .checked_sub(ms)
                .context("first Send preceded OpenCode plugin activation")
        })
        .transpose()?;
    let post_launch_plugin_updated_count = app_events
        .iter()
        .filter(|event| is_location_event(event, "plugin.updated", &readiness.directory))
        .count();
    Ok(json!({
        "directory": readiness.directory,
        "provider": readiness.provider,
        "model": readiness.model,
        "initial_plugin_count": readiness.initial_plugin_count,
        "plugin_count": readiness.plugin_count,
        "active_plugin_count": readiness.active_plugin_count,
        "model_count": readiness.model_count,
        "plugin_updated_seen": readiness.plugin_updated_seen,
        "plugin_updated_unix_ms": readiness.plugin_updated_unix_ms,
        "started_unix_ms": readiness.started_unix_ms,
        "ready_unix_ms": readiness.ready_unix_ms,
        "elapsed_ms": readiness.elapsed_ms,
        "first_send_unix_ms": first_send,
        "ready_to_first_send_ms": ready_to_first_send_ms,
        "plugin_updated_to_first_send_ms": plugin_updated_to_first_send_ms,
        "post_launch_plugin_updated_count": post_launch_plugin_updated_count,
    }))
}

fn stage_with_capture(
    capture: &Capture,
    directory: &str,
    provider: &str,
    model: &str,
    timeout: Duration,
    mut get: impl FnMut(&str, u64) -> Result<Value>,
) -> Result<Readiness> {
    let started = Instant::now();
    let deadline = started + timeout;
    let started_unix_ms = now_unix_ms();

    let connect_budget = timeout.min(CONNECT_TIMEOUT);
    ensure!(
        capture
            .wait_for(connect_budget, |event| {
                event["type"].as_str() == Some("server.connected")
            })
            .is_some(),
        "OpenCode /api/event never emitted server.connected within {}ms",
        connect_budget.as_millis()
    );

    let plugin_route = location_route("/api/plugin", directory);
    let initial = get(&plugin_route, remaining_secs(deadline)?)?;
    require_location(&initial, directory, "/api/plugin")?;
    let initial_plugin_count = initial["data"]
        .as_array()
        .context("initial /api/plugin response has no data array")?
        .len();

    let (plugin_updated_seen, plugin_updated_unix_ms) = if initial_plugin_count == 0 {
        let wait_budget = remaining(deadline)?;
        let Some(event) = capture.wait_for(wait_budget, |event| {
            is_location_event(event, "plugin.updated", directory)
        }) else {
            bail!(
                "OpenCode never emitted plugin.updated for {directory} within {}ms",
                wait_budget.as_millis()
            );
        };
        (true, event["created"].as_u64())
    } else {
        let observed = capture.wait_for(Duration::ZERO, |event| {
            is_location_event(event, "plugin.updated", directory)
        });
        (
            observed.is_some(),
            observed.and_then(|event| event["created"].as_u64()),
        )
    };

    let plugins = get(&plugin_route, remaining_secs(deadline)?)?;
    require_location(&plugins, directory, "/api/plugin")?;
    let plugin_list = plugins["data"]
        .as_array()
        .context("post-activation /api/plugin response has no data array")?;
    let active_plugin_count = plugin_list
        .iter()
        .filter(|plugin| plugin["state"]["status"].as_str() == Some("active"))
        .count();
    ensure!(
        !plugin_list.is_empty() && active_plugin_count > 0,
        "post-activation /api/plugin for {directory} reported {} plugins ({active_plugin_count} active)",
        plugin_list.len()
    );

    let model_route = location_route("/api/model", directory);
    let models = get(&model_route, remaining_secs(deadline)?)?;
    require_location(&models, directory, "/api/model")?;
    let model_list = models["data"]
        .as_array()
        .context("/api/model response has no data array")?;
    ensure!(
        model_list
            .iter()
            .any(|entry| matches_model(entry, provider, model)),
        "/api/model for {directory} does not list {provider}/{model} ({} models)",
        model_list.len()
    );

    let ready_unix_ms = now_unix_ms();
    let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    Ok(Readiness {
        directory: directory.to_owned(),
        provider: provider.to_owned(),
        model: model.to_owned(),
        initial_plugin_count,
        plugin_count: plugin_list.len(),
        active_plugin_count,
        model_count: model_list.len(),
        plugin_updated_seen,
        plugin_updated_unix_ms,
        started_unix_ms,
        ready_unix_ms,
        elapsed_ms,
    })
}

fn attach_event_summary(error: anyhow::Error, events: &[Value], directory: &str) -> anyhow::Error {
    let kinds: Vec<&str> = events
        .iter()
        .filter(|event| {
            event["location"]["directory"].as_str().is_none()
                || event["location"]["directory"].as_str() == Some(directory)
        })
        .filter_map(|event| event["type"].as_str())
        .collect();
    error.context(format!(
        "OpenCode readiness failed for {directory} (observed {} matching events: [{}])",
        kinds.len(),
        kinds.join(", ")
    ))
}

fn remaining(deadline: Instant) -> Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|duration| !duration.is_zero())
        .context("OpenCode readiness deadline expired")
}

fn remaining_secs(deadline: Instant) -> Result<u64> {
    Ok(remaining(deadline)?.as_secs().max(1))
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}

fn location_route(route: &str, directory: &str) -> String {
    let encoded = utf8_percent_encode(directory, NON_ALPHANUMERIC);
    format!("{route}?location%5Bdirectory%5D={encoded}")
}

fn is_location_event(event: &Value, kind: &str, directory: &str) -> bool {
    event["type"].as_str() == Some(kind)
        && event["location"]["directory"].as_str() == Some(directory)
}

fn require_location(body: &Value, directory: &str, route: &str) -> Result<()> {
    let seen = body["location"]["directory"].as_str();
    ensure!(
        seen == Some(directory),
        "{route} answered for location {seen:?}, expected {directory}"
    );
    Ok(())
}

fn matches_model(entry: &Value, provider: &str, model: &str) -> bool {
    entry["providerID"].as_str() == Some(provider)
        && (entry["id"].as_str() == Some(model) || entry["modelID"].as_str() == Some(model))
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;

    use super::*;

    /// Minimal chunked SSE listener controlled by an explicit channel of frames.
    fn sse_server(rx: mpsc::Receiver<Value>) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut req = [0u8; 2048];
            let _ = stream.read(&mut req);
            let connected = "data: {\"type\":\"server.connected\",\"data\":{}}\n\n";
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                 Transfer-Encoding: chunked\r\n\r\n{:x}\r\n{connected}\r\n",
                connected.len()
            )
            .unwrap();
            stream.flush().unwrap();
            for event in rx {
                let frame = format!("data: {event}\n\n");
                if write!(stream, "{:x}\r\n{frame}\r\n", frame.len()).is_err() {
                    break;
                }
                let _ = stream.flush();
            }
            let _ = write!(stream, "0\r\n\r\n");
        });
        (format!("http://127.0.0.1:{port}"), handle)
    }

    fn active_plugins(dir: &str) -> Value {
        json!({
            "location": {"directory": dir},
            "data": [{"id": "opencode.builtin", "state": {"status": "active"}}],
        })
    }

    fn plugin_event(dir: &str, created: u64) -> Value {
        json!({
            "type": "plugin.updated", "created": created,
            "location": {"directory": dir}, "data": {},
        })
    }

    #[test]
    fn cold_location_waits_for_exact_plugin_updated_and_verifies_model_inventory() {
        let dir = "/tmp/rune-cold/work";
        let (tx, rx) = mpsc::channel();
        let (url, server) = sse_server(rx);
        let capture = Capture::start(&url, "pw").unwrap();
        let mut calls = Vec::new();
        let mut activated = false;

        let readiness = stage_with_capture(
            &capture,
            dir,
            PROVIDER,
            MODEL,
            Duration::from_secs(3),
            |route, _| {
                calls.push(route.to_owned());
                if route.starts_with("/api/plugin?") && !activated {
                    activated = true;
                    let tx = tx.clone();
                    thread::spawn(move || {
                        // Wrong directory must not unblock target readiness.
                        let _ = tx.send(plugin_event("/tmp/other", 999));
                        thread::sleep(Duration::from_millis(80));
                        let _ = tx.send(plugin_event(dir, 1_796_950_562_340));
                    });
                    return Ok(json!({"location": {"directory": dir}, "data": []}));
                }
                if route.starts_with("/api/plugin?") {
                    return Ok(active_plugins(dir));
                }
                Ok(json!({
                    "location": {"directory": dir},
                    "data": [{"providerID": PROVIDER, "id": MODEL}],
                }))
            },
        )
        .unwrap();
        drop(tx);
        let events = capture.finish();
        server.join().unwrap();

        assert_eq!(
            (
                readiness.initial_plugin_count,
                readiness.plugin_count,
                readiness.active_plugin_count,
                readiness.model_count,
            ),
            (0, 1, 1, 1)
        );
        assert!(readiness.plugin_updated_seen && readiness.elapsed_ms >= 70);
        assert_eq!(readiness.plugin_updated_unix_ms, Some(1_796_950_562_340));
        assert_eq!(
            calls,
            [
                location_route("/api/plugin", dir),
                location_route("/api/plugin", dir),
                location_route("/api/model", dir),
            ]
        );
        assert!(
            events
                .iter()
                .any(|ev| is_location_event(ev, "plugin.updated", dir))
        );
    }

    #[test]
    fn early_empty_plugin_read_without_plugin_updated_fails_bounded() {
        let dir = "/tmp/rune-stalled/work";
        let (tx, rx) = mpsc::channel();
        let (url, server) = sse_server(rx);
        let capture = Capture::start(&url, "pw").unwrap();
        let err = stage_with_capture(
            &capture,
            dir,
            PROVIDER,
            MODEL,
            Duration::from_millis(200),
            |_, _| Ok(json!({"location": {"directory": dir}, "data": []})),
        )
        .unwrap_err();
        drop(tx);
        let _ = capture.finish();
        server.join().unwrap();
        assert!(err.to_string().contains("never emitted plugin.updated"));
    }

    #[test]
    fn plugin_updated_without_configured_model_is_rejected() {
        let dir = "/tmp/rune-no-model/work";
        let (tx, rx) = mpsc::channel();
        let (url, server) = sse_server(rx);
        let capture = Capture::start(&url, "pw").unwrap();
        let mut first = true;
        let err = stage_with_capture(
            &capture,
            dir,
            PROVIDER,
            MODEL,
            Duration::from_secs(2),
            |route, _| {
                if route.starts_with("/api/plugin?") && first {
                    first = false;
                    let _ = tx.send(plugin_event(dir, 100));
                    return Ok(json!({"location": {"directory": dir}, "data": []}));
                }
                if route.starts_with("/api/plugin?") {
                    return Ok(active_plugins(dir));
                }
                Ok(json!({"location": {"directory": dir}, "data": []}))
            },
        )
        .unwrap_err();
        drop(tx);
        let _ = capture.finish();
        server.join().unwrap();
        assert!(
            err.to_string()
                .contains("does not list local-stub/stub-echo")
        );
    }

    #[test]
    fn already_warm_location_succeeds_without_waiting_for_another_event() {
        let dir = "/tmp/rune-warm/work";
        let (tx, rx) = mpsc::channel();
        let (url, server) = sse_server(rx);
        let capture = Capture::start(&url, "pw").unwrap();
        let readiness = stage_with_capture(
            &capture,
            dir,
            PROVIDER,
            MODEL,
            Duration::from_secs(2),
            |route, _| {
                if route.starts_with("/api/plugin?") {
                    return Ok(active_plugins(dir));
                }
                Ok(json!({
                    "location": {"directory": dir},
                    "data": [{"providerID": PROVIDER, "id": MODEL}],
                }))
            },
        )
        .unwrap();
        drop(tx);
        let _ = capture.finish();
        server.join().unwrap();
        assert_eq!(
            (
                readiness.initial_plugin_count,
                readiness.plugin_count,
                readiness.model_count
            ),
            (1, 1, 1)
        );
    }

    #[test]
    fn first_send_requires_a_valid_timestamp_after_readiness() {
        let readiness = Readiness {
            directory: "/tmp/work".into(),
            provider: PROVIDER.into(),
            model: MODEL.into(),
            initial_plugin_count: 0,
            plugin_count: 108,
            active_plugin_count: 108,
            model_count: 1,
            plugin_updated_seen: true,
            plugin_updated_unix_ms: Some(1_000),
            started_unix_ms: 900,
            ready_unix_ms: 1_050,
            elapsed_ms: 150,
        };
        for bad in [
            json!({}),
            json!({"first_send_unix_ms": null}),
            json!({"first_send_unix_ms": "2500"}),
            json!({"first_send_unix_ms": -1}),
            json!({"first_send_unix_ms": 0}),
        ] {
            assert!(
                readiness_evidence(&readiness, &bad, &[])
                    .unwrap_err()
                    .to_string()
                    .contains("no valid first_send_unix_ms")
            );
        }

        let ordered =
            readiness_evidence(&readiness, &json!({"first_send_unix_ms": 2_500}), &[]).unwrap();
        assert_eq!(ordered["ready_to_first_send_ms"], 1_450);
        assert_eq!(ordered["plugin_updated_to_first_send_ms"], 1_500);

        assert!(
            readiness_evidence(&readiness, &json!({"first_send_unix_ms": 1_020}), &[]).is_err()
        );
    }
}
