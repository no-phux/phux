//! What an OpenCode server offers the composer's pickers and slash menu: its
//! providers, models, agents, configured model, and slash commands, read for
//! one session's directory on a thread of its own, as OpenCode's desktop app
//! reads them (`/api/provider`, `/api/model`, `/api/agent`, `/api/config`,
//! `/api/command`, each with `location[directory]`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::Duration;

use opencode_kit::client::Server;
use opencode_kit::integration::location_query;
use rune::Waker;
use serde_json::Value;

/// One read of a server's catalog for `directory`. A list that didn't
/// come is `None`; what did come still loads.
#[derive(Debug, Clone, Default)]
pub(in crate::features::opencode) struct Catalog {
    pub(in crate::features::opencode) directory: String,
    pub(in crate::features::opencode) providers: Option<Value>,
    pub(in crate::features::opencode) models: Option<Value>,
    pub(in crate::features::opencode) agents: Option<Value>,
    pub(in crate::features::opencode) config: Option<Value>,
    pub(in crate::features::opencode) commands: Option<Value>,
}

impl Catalog {
    /// Whether the lists the pickers can't do without came with something
    /// in them: a server that has only just started lists no models until
    /// its providers load.
    pub(in crate::features::opencode) fn complete(&self) -> bool {
        let listed = |list: &Option<Value>| {
            list.as_ref()
                .and_then(Value::as_array)
                .is_some_and(|l| !l.is_empty())
        };
        listed(&self.models) && listed(&self.agents)
    }
}

/// A reply's list: OpenCode's `{ data: [...] }`, or a bare list.
fn list(reply: Value) -> Option<Value> {
    let list = match reply {
        Value::Object(mut map) => map.remove("data")?,
        other => other,
    };
    list.is_array().then_some(list)
}

/// Retry delays on HTTP 503 while a fresh OpenCode server finishes starting,
/// matching `Server::get_ready`, but interruptible via `cancelled`.
const RETRY_DELAYS_MS: [u64; 5] = [250, 500, 1_000, 2_000, 4_000];
const CANCEL_POLL_MS: u64 = 50;

fn sleep_cancellable(total_ms: u64, cancelled: &AtomicBool) -> bool {
    let mut left = total_ms;
    while left > 0 {
        if cancelled.load(Ordering::Relaxed) {
            return false;
        }
        let step = left.min(CANCEL_POLL_MS);
        std::thread::sleep(Duration::from_millis(step));
        left -= step;
    }
    !cancelled.load(Ordering::Relaxed)
}

fn get_cancellable(
    server: &Server,
    path: &str,
    cancelled: &AtomicBool,
    auth_rejected: &AtomicBool,
) -> Option<Value> {
    let waits = RETRY_DELAYS_MS
        .iter()
        .copied()
        .map(Some)
        .chain(std::iter::once(None));
    for delay_ms in waits {
        if cancelled.load(Ordering::Relaxed) {
            return None;
        }
        match opencode_kit::async_task::block_on_fast(server.get(path)) {
            Ok(v) => return Some(v),
            Err(err) if matches!(err.status(), Some(401 | 403)) => {
                auth_rejected.store(true, Ordering::Release);
                return None;
            }
            Err(err) if err.status() == Some(503) => {
                let ms = delay_ms?;
                if !sleep_cancellable(ms, cancelled) {
                    return None;
                }
            }
            Err(_) => return None,
        }
    }
    None
}

/// Read `server`'s catalog for `directory` concurrently across its four
/// endpoints, stopping early if `cancelled` flips and flagging `auth_rejected`
/// on HTTP 401/403. Blocks: off the window's thread only.
pub(in crate::features::opencode) fn read_cancellable(
    server: &Server,
    directory: &str,
    cancelled: &AtomicBool,
    auth_rejected: &AtomicBool,
) -> Catalog {
    if cancelled.load(Ordering::Relaxed) {
        return Catalog {
            directory: directory.to_owned(),
            ..Catalog::default()
        };
    }
    let q = location_query(Some(directory));
    let get = |path: &str| get_cancellable(server, &format!("{path}{q}"), cancelled, auth_rejected);
    std::thread::scope(|scope| {
        let providers = scope.spawn(|| get("/api/provider").and_then(list));
        let models = scope.spawn(|| get("/api/model").and_then(list));
        let agents = scope.spawn(|| get("/api/agent").and_then(list));
        let commands = scope.spawn(|| get("/api/command").and_then(list));
        let config = get("/api/config");
        Catalog {
            directory: directory.to_owned(),
            providers: providers.join().ok().flatten(),
            models: models.join().ok().flatten(),
            agents: agents.join().ok().flatten(),
            // `load_config` reads the whole reply.
            config,
            commands: commands.join().ok().flatten(),
        }
    })
}

#[cfg(test)]
pub(in crate::features::opencode) fn read(server: &Server, directory: &str) -> Catalog {
    read_cancellable(
        server,
        directory,
        &AtomicBool::new(false),
        &AtomicBool::new(false),
    )
}

/// Read `server`'s catalog for `directory` on a thread, sending it on
/// `to` and waking the window when it lands (unless `cancelled` flipped).
/// False when no thread could start.
pub(in crate::features::opencode) fn spawn(
    server: Server,
    directory: String,
    to: Sender<Catalog>,
    wake: Waker,
    cancelled: Arc<AtomicBool>,
    auth_rejected: Arc<AtomicBool>,
) -> bool {
    std::thread::Builder::new()
        .name("opencode-catalog".to_owned())
        .spawn(move || {
            let catalog = read_cancellable(&server, &directory, &cancelled, &auth_rejected);
            if auth_rejected.load(Ordering::Acquire) {
                wake();
                return;
            }
            if !cancelled.load(Ordering::Relaxed) && to.send(catalog).is_ok() {
                wake();
            }
        })
        .is_ok()
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    use super::*;

    /// A fixture OpenCode server on a loopback port: it answers each GET
    /// with a list named after its path, except `/api/agent`, which it
    /// refuses, and reports each request line and its Basic header.
    fn fixture() -> (String, std::sync::mpsc::Receiver<(String, String)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (to, from) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let mut auth = String::new();
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    if header.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = header
                        .strip_prefix("authorization: ")
                        .or_else(|| header.strip_prefix("Authorization: "))
                    {
                        auth = v.trim().to_owned();
                    }
                }
                let path = line.split(' ').nth(1).unwrap_or_default().to_owned();
                let name = path.split('?').next().unwrap_or_default().to_owned();
                let (status, body) = match name.as_str() {
                    "/api/agent" => ("500 Internal Server Error", "{}".to_owned()),
                    "/api/config" => ("200 OK", r#"{"model":"anthropic/sonnet"}"#.to_owned()),
                    "/api/model" => ("200 OK", r#"{"data":[{"id":"sonnet"}]}"#.to_owned()),
                    _ => ("200 OK", format!(r#"[{{"id":"{name}"}}]"#)),
                };
                let reply = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = to.send((path, auth));
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        (url, from)
    }

    #[test]
    fn a_catalog_is_read_for_the_sessions_directory_with_the_password() {
        let (url, asked) = fixture();
        let server = Server::anonymous(&url).with_password("hunter2");
        let catalog = read(&server, "/work/my phux");
        let mut seen: Vec<(String, String)> = asked.try_iter().collect();
        seen.sort();
        let paths: Vec<&str> = seen.iter().map(|(p, _)| p.as_str()).collect();
        let q = "?location%5Bdirectory%5D=%2Fwork%2Fmy%20phux";
        assert_eq!(
            paths,
            [
                format!("/api/agent{q}"),
                format!("/api/command{q}"),
                format!("/api/config{q}"),
                format!("/api/model{q}"),
                format!("/api/provider{q}"),
            ]
        );
        // `opencode:hunter2`, as OpenCode's Basic sign-in takes it.
        assert!(
            seen.iter()
                .all(|(_, a)| a == "Basic b3BlbmNvZGU6aHVudGVyMg=="),
            "{seen:?}"
        );
        assert_eq!(catalog.directory, "/work/my phux");
        assert_eq!(
            catalog.providers,
            Some(serde_json::json!([{ "id": "/api/provider" }]))
        );
        assert_eq!(
            catalog.models,
            Some(serde_json::json!([{ "id": "sonnet" }]))
        );
        assert_eq!(catalog.agents, None, "a list that didn't come");
        assert_eq!(
            catalog.commands,
            Some(serde_json::json!([{ "id": "/api/command" }]))
        );
        assert_eq!(catalog.config.unwrap()["model"], "anthropic/sonnet");
        assert!(!read(&server, "/work").complete());
    }
}
