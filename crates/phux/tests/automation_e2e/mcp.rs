//! A `phux-mcp` stdio session for the tests that drive tools over the real
//! adapter, CLI and server.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::{common, runner};

const DEADLINE: Duration = Duration::from_secs(20);

pub(crate) struct Mcp {
    child: Child,
    stdin: std::process::ChildStdin,
    lines: Receiver<String>,
    id: u32,
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Mcp {
    /// Start `phux-mcp` against `socket` under `profile`, with what
    /// `configure` adds to the command, and initialize it.
    pub(crate) fn start(
        socket: &Path,
        profile: &str,
        configure: impl FnOnce(&mut Command),
    ) -> Self {
        let mut command = Command::new(runner::mcp_bin());
        for key in common::ambient_phux_keys() {
            command.env_remove(key);
        }
        command
            .env("PHUX_SOCKET", socket)
            .env("PHUX_PROFILE", profile)
            .env(common::NO_UPDATE_CHECK_ENV, common::NO_UPDATE_CHECK_VALUE)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        configure(&mut command);
        let mut child = command.spawn().expect("spawn phux-mcp");
        let stdin = child.stdin.take().expect("mcp stdin");
        let stdout = child.stdout.take().expect("mcp stdout");
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let mut mcp = Self {
            child,
            stdin,
            lines,
            id: 0,
        };
        let initialized = mcp.request("initialize", &json!({"protocolVersion": "2025-06-18"}));
        assert_eq!(
            initialized["protocolVersion"], "2025-06-18",
            "{initialized}"
        );
        mcp
    }

    pub(crate) fn request(&mut self, method: &str, params: &Value) -> Value {
        self.id += 1;
        let id = self.id;
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(self.stdin, "{message}").expect("write mcp");
        self.stdin.flush().expect("flush mcp");
        let deadline = Instant::now() + DEADLINE;
        while Instant::now() < deadline {
            match self.lines.recv_timeout(Duration::from_millis(200)) {
                Ok(line) => {
                    let Ok(response) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    if response["id"] != id {
                        continue;
                    }
                    assert!(response.get("error").is_none(), "{response}");
                    return response["result"].clone();
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(err) => panic!("mcp closed while waiting for {method}: {err}"),
            }
        }
        panic!("mcp timed out waiting for {method}");
    }

    /// Call `name` and return its document, which must be a success that
    /// matches the tool's published `outputSchema`.
    pub(crate) fn call(&mut self, name: &str, arguments: &Value) -> Value {
        let tools = self.request("tools/list", &json!({}));
        let result = self.request("tools/call", &json!({"name": name, "arguments": arguments}));
        assert_eq!(result["isError"], false, "{name}: {result}");
        let document = result["structuredContent"].clone();
        let tool = tools["tools"]
            .as_array()
            .and_then(|tools| tools.iter().find(|tool| tool["name"] == name))
            .unwrap_or_else(|| panic!("{name} is not in the catalog"));
        let validator = jsonschema::validator_for(&tool["outputSchema"])
            .unwrap_or_else(|err| panic!("{name}'s outputSchema: {err}"));
        let errors: Vec<String> = validator
            .iter_errors(&document)
            .map(|e| e.to_string())
            .collect();
        assert!(errors.is_empty(), "{name}: {errors:?}; document={document}");
        document
    }
}
