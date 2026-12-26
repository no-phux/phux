//! Bounded, shell-free adapter to the canonical `phux` CLI JSON surface.
//!
//! The residue tools (rows marked [`Exec::Cli`] in [`crate::tool_table`]) run
//! here, and on a 2.0 server every other that asks it ([`crate::line_two`]). The
//! child gets its words on standard input (never through a shell), runs under a
//! deadline, is killed on cancel, and its output is drained under fixed memory
//! caps.

#![allow(
    clippy::similar_names,
    reason = "argv and parsed args are deliberately adjacent at the adapter boundary"
)]

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt as _};
use tokio::process::{Child, ChildStderr, ChildStdout, Command};

use crate::tool_table::{self, Exec};
use crate::tools::ToolError;
#[cfg(test)]
use crate::tools::strict_object;
use crate::words;

/// A screen with the style of every cell, or a picture, may take some of it.
const STDOUT_LIMIT: usize = 16 * 1024 * 1024;
const STDERR_LIMIT: usize = 64 * 1024;
pub(crate) const DEFAULT_CALL_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug)]
pub(crate) struct CliAdapter {
    program: OsString,
}

/// The `phux` binary that this is, or the one that replaced it, else `phux` on `PATH`.
pub(crate) fn phux_program() -> OsString {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("phux")))
        .filter(|path| path.is_file())
        .map_or_else(|| OsString::from("phux"), PathBuf::into_os_string)
}

#[derive(Debug)]
pub(crate) struct CliOutput {
    pub(crate) stdout: String,
    /// Kept for verbs whose allowed non-zero exit is sometimes a result and
    /// sometimes a failure (`status`, `doctor`): they decide from stdout.
    pub(crate) stderr: String,
}

impl CliAdapter {
    /// The adapter for `tool`, which must be on the CLI residue.
    ///
    /// # Errors
    ///
    /// Refuses a tool whose [`tool_table`] row is not [`Exec::Cli`]: it runs
    /// in-process, and reaching this is a defect, not a fallback.
    pub(crate) fn for_residue(tool: &str) -> Result<Self, ToolError> {
        match tool_table::row(tool).map(|row| row.exec) {
            Some(Exec::Cli(_)) => Ok(Self::discover()),
            _ => Err(ToolError::new(format!(
                "internal error: {tool} runs in-process and must not spawn the phux CLI"
            ))),
        }
    }

    pub(crate) fn discover() -> Self {
        Self {
            program: phux_program(),
        }
    }

    #[cfg(test)]
    pub(crate) fn new(program: impl Into<OsString>) -> Self {
        Self {
            program: program.into(),
        }
    }

    pub(crate) async fn run_json<I, S>(
        &self,
        args: I,
        timeout: Duration,
    ) -> Result<Value, ToolError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let output = self.run(args, timeout).await?;
        serde_json::from_str(&output.stdout).map_err(|err| {
            ToolError::new(format!(
                "phux returned malformed JSON: {err}; stdout={}",
                phux_protocol::text::quoted(&output.stdout)
            ))
        })
    }

    /// Like [`Self::run_json`], but a nonzero exit is data: `phux run --json`
    /// prints its `RunResult` and then mirrors the command's exit code, so no
    /// allow-list can name the codes up front. Without a parseable document
    /// the stderr failure is reported as [`Self::run`] would.
    pub(crate) async fn run_json_mirrored_exit<I, S>(
        &self,
        args: I,
        timeout: Duration,
    ) -> Result<Value, ToolError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let (status, output) = self.execute(args, timeout).await?;
        serde_json::from_str(&output.stdout).map_err(|err| {
            check_exit(status, &output.stderr, &[])
                .err()
                .unwrap_or_else(|| {
                    ToolError::new(format!(
                        "phux returned malformed JSON: {err}; stdout={}",
                        phux_protocol::text::quoted(&output.stdout)
                    ))
                })
        })
    }

    pub(crate) async fn run<I, S>(&self, args: I, timeout: Duration) -> Result<CliOutput, ToolError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.run_allowing(args, timeout, &[]).await
    }

    /// Like [`Self::run`], but each code in `allowed` is a completion whose
    /// document rides on stdout (`agent wait`'s 124: no transition observed).
    pub(crate) async fn run_allowing<I, S>(
        &self,
        args: I,
        timeout: Duration,
        allowed: &[i32],
    ) -> Result<CliOutput, ToolError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let (status, output) = self.execute(args, timeout).await?;
        check_exit(status, &output.stderr, allowed)?;
        Ok(output)
    }

    /// Spawn, drain both pipes under `timeout`, and decode them.
    /// Whoever calls judges the exit.
    pub(crate) async fn execute<I, S>(
        &self,
        args: I,
        timeout: Duration,
    ) -> Result<(ExitStatus, CliOutput), ToolError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let (status, stdout, stderr) = self.execute_raw(args, None, timeout).await?;
        let stdout = String::from_utf8_lossy(&stdout).into_owned();
        Ok((status, CliOutput { stdout, stderr }))
    }

    /// [`Self::execute`] for a verb that reads `input`, or prints no text: the
    /// bytes of its standard output, and what it said on standard error.
    pub(crate) async fn execute_raw<I, S>(
        &self,
        args: I,
        input: Option<String>,
        timeout: Duration,
    ) -> Result<(ExitStatus, Vec<u8>, String), ToolError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let (mut child, stdout, stderr) = self.spawn_capturing(args, input)?;
        let (status, stdout, stderr) = drain_within(&mut child, stdout, stderr, timeout).await?;
        let stdout = whole(stdout, "stdout", STDOUT_LIMIT)?;
        let stderr = whole(stderr, "stderr", STDERR_LIMIT)?;
        let stderr = String::from_utf8_lossy(&stderr).into_owned();
        Ok((status, stdout, stderr))
    }

    /// Spawn the CLI with `args` and take both pipes so the caller can drain
    /// them under its own deadline. No shell reads `args`, and nobody sees
    /// them in `ps`: they go to its standard input ([`crate::words`]), and
    /// `input` after them.
    pub(crate) fn spawn_capturing<I, S>(
        &self,
        args: I,
        input: Option<String>,
    ) -> Result<CapturedChild, ToolError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        #[cfg(test)]
        spawn_record::note(&self.program);
        let words: Vec<String> = args.into_iter().map(Into::into).collect();
        let mut line = json!(words).to_string();
        line.push('\n');
        if line.len() as u64 > words::LIMIT {
            return Err(ToolError::new(format!(
                "the arguments are over {} bytes",
                words::LIMIT
            )));
        }
        line.push_str(&input.unwrap_or_default());
        let mut child = Command::new(&self.program)
            .arg(words::ON_STDIN)
            // From `packaging/phux-mcp`. A server started here would hand it to every agent in it.
            .env_remove("PHUX_MCP_PID")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|err| ToolError::new(format!("could not execute phux CLI: {err}")))?;
        if let Some(mut pipe) = child.stdin.take() {
            // It ends with the child, which may leave some unread.
            tokio::spawn(async move { drop(pipe.write_all(line.as_bytes()).await) });
        }
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| ToolError::new("could not capture phux stdout"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| ToolError::new("could not capture phux stderr"))?;
        Ok((child, stdout, stderr))
    }
}

/// A spawned CLI child together with the two pipes taken from it.
type CapturedChild = (Child, ChildStdout, ChildStderr);

/// Wait for the child while draining both pipes, killing it if `timeout`
/// elapses first. Child lifetime is bounded here and nowhere else.
async fn drain_within(
    child: &mut Child,
    stdout: ChildStdout,
    stderr: ChildStderr,
    timeout: Duration,
) -> Result<(ExitStatus, BoundedBytes, BoundedBytes), ToolError> {
    let execution = async {
        let (status, stdout, stderr) = tokio::join!(
            child.wait(),
            read_bounded(stdout, STDOUT_LIMIT),
            read_bounded(stderr, STDERR_LIMIT),
        );
        Ok::<_, std::io::Error>((status?, stdout?, stderr?))
    };
    let result = Box::pin(tokio::time::timeout(timeout, execution)).await;
    if let Ok(result) = result {
        result.map_err(|err| ToolError::new(format!("phux CLI I/O failed: {err}")))
    } else {
        let _ = child.kill().await;
        Err(ToolError::new(format!(
            "phux CLI exceeded the {}s tool deadline",
            timeout.as_secs_f64()
        )))
    }
}

/// One drained stream, rejecting it when the fixed memory cap clipped it: a
/// truncated document is not a document.
fn whole(drained: BoundedBytes, stream: &str, limit: usize) -> Result<Vec<u8>, ToolError> {
    if drained.truncated {
        return Err(ToolError::new(format!(
            "phux CLI {stream} exceeded {limit} bytes"
        )));
    }
    Ok(drained.bytes)
}

/// All that `stderr` says, under the cap.
pub(crate) async fn read_stderr(stderr: ChildStderr) -> Result<String, ToolError> {
    let read = read_bounded(stderr, STDERR_LIMIT).await;
    let read = read.map_err(|err| ToolError::new(format!("phux CLI I/O failed: {err}")))?;
    whole(read, "stderr", STDERR_LIMIT).map(|said| String::from_utf8_lossy(&said).into_owned())
}

/// A non-zero exit is a failure unless the caller allowed that exact code;
/// the child's own stderr line becomes the error message when it wrote one.
fn check_exit(status: ExitStatus, stderr: &str, allowed: &[i32]) -> Result<(), ToolError> {
    if status.success() || status.code().is_some_and(|code| allowed.contains(&code)) {
        return Ok(());
    }
    let message = stderr.trim();
    Err(ToolError::new(if message.is_empty() {
        format!("phux CLI exited with {status}")
    } else {
        message.to_owned()
    }))
}

#[derive(Debug)]
struct BoundedBytes {
    bytes: Vec<u8>,
    truncated: bool,
}

async fn read_bounded(
    mut reader: impl AsyncRead + Unpin,
    limit: usize,
) -> std::io::Result<BoundedBytes> {
    let mut bytes = Vec::with_capacity(limit.min(8192));
    let mut truncated = false;
    let mut chunk = Box::new([0u8; 8192]);
    loop {
        let read = reader.read(chunk.as_mut()).await?;
        if read == 0 {
            break;
        }
        let remaining = limit.saturating_sub(bytes.len());
        let keep = remaining.min(read);
        bytes.extend_from_slice(&chunk[..keep]);
        truncated |= keep < read;
    }
    Ok(BoundedBytes { bytes, truncated })
}

pub(crate) fn bounded_string(
    args: &Value,
    key: &str,
    required: bool,
) -> Result<Option<String>, ToolError> {
    let Some(value) = args.get(key) else {
        return if required {
            Err(ToolError::new(format!("missing required string `{key}`")))
        } else {
            Ok(None)
        };
    };
    let value = value
        .as_str()
        .ok_or_else(|| ToolError::new(format!("`{key}` must be a string")))?;
    if value.is_empty() || value.len() > 4096 {
        return Err(ToolError::new(format!(
            "`{key}` must contain 1..=4096 bytes"
        )));
    }
    Ok(Some(value.to_owned()))
}

pub(crate) fn bounded_strings(
    args: &Value,
    key: &str,
    required: bool,
) -> Result<Vec<String>, ToolError> {
    let Some(value) = args.get(key) else {
        return if required {
            Err(ToolError::new(format!("missing required array `{key}`")))
        } else {
            Ok(Vec::new())
        };
    };
    let values = value
        .as_array()
        .ok_or_else(|| ToolError::new(format!("`{key}` must be an array")))?;
    if values.len() > 64 || (required && values.is_empty()) {
        return Err(ToolError::new(format!(
            "`{key}` must contain {}..=64 strings",
            usize::from(required)
        )));
    }
    values
        .iter()
        .map(|value| {
            let value = value
                .as_str()
                .ok_or_else(|| ToolError::new(format!("`{key}` must contain only strings")))?;
            if value.is_empty() || value.len() > 4096 {
                return Err(ToolError::new(format!(
                    "each `{key}` entry must contain 1..=4096 bytes"
                )));
            }
            Ok(value.to_owned())
        })
        .collect()
}

/// Test-only record of every CLI spawn this thread attempted. Thread-local:
/// a `#[tokio::test]` runs on its own thread, so parallel tests stay apart.
#[cfg(test)]
pub(crate) mod spawn_record {
    use std::cell::RefCell;
    use std::ffi::OsStr;

    thread_local! {
        static SPAWNED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn note(program: &OsStr) {
        SPAWNED.with(|spawned| {
            spawned
                .borrow_mut()
                .push(program.to_string_lossy().into_owned());
        });
    }

    /// Drain and return what this thread spawned since the last call.
    pub(crate) fn take() -> Vec<String> {
        SPAWNED.with(|spawned| std::mem::take(&mut *spawned.borrow_mut()))
    }
}

/// Shared fake `phux` executables for the tool tests.
#[cfg(test)]
pub(crate) mod fake {
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    use tempfile::TempDir;

    use super::CliAdapter;
    use crate::words::ON_STDIN;

    /// A fake `phux` that logs its words to the returned path, then runs
    /// `body`; `{dir}` in `body` is the temp directory. It fails when a word is
    /// on its command line, where everybody would see it.
    pub(crate) fn cli(body: &str) -> (TempDir, CliAdapter, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let log = temp.path().join("argv");
        let executable = temp.path().join("phux");
        let script = format!(
            r#"#!/bin/sh
[ "$*" = '{ON_STDIN}' ] || exit 99
IFS= read -r line
printf '%s' "$line" > '{log}'
IFS='
'
set -f
set -- $(printf '%s' "$line" | sed 's/^\["//; s/"\]$//; s/","/\
/g')
unset IFS
{body}"#,
            log = log.display(),
            body = body.replace("{dir}", &temp.path().display().to_string()),
        );
        std::fs::write(&executable, script).unwrap();
        let mut permissions = std::fs::metadata(&executable).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&executable, permissions).unwrap();
        (temp, CliAdapter::new(executable), log)
    }

    /// A fake `phux` that prints `stdout` and `stderr` verbatim and exits
    /// `code`.
    pub(crate) fn scripted(
        stdout: &str,
        stderr: &str,
        code: i32,
    ) -> (TempDir, CliAdapter, PathBuf) {
        let made = cli(&format!(
            "cat '{{dir}}/stdout'\ncat '{{dir}}/stderr' >&2\nexit {code}\n"
        ));
        std::fs::write(made.0.path().join("stdout"), stdout).unwrap();
        std::fs::write(made.0.path().join("stderr"), stderr).unwrap();
        made
    }

    /// The words the fake CLI logged on its last run.
    pub(crate) fn logged(log: &Path) -> Vec<String> {
        serde_json::from_slice(&std::fs::read(log).unwrap()).unwrap()
    }

    /// Run the CLI-backed tool `name` through `adapter` and assert it
    /// executed exactly `expected`; returns the tool's document.
    pub(crate) async fn assert_argv(
        adapter: &CliAdapter,
        log: &Path,
        name: &str,
        args: serde_json::Value,
        expected: &[&str],
    ) -> serde_json::Value {
        let result = crate::tools::call_with_adapter(name, &args, adapter)
            .await
            .unwrap_or_else(|err| panic!("{name} {args} failed: {err:?}"));
        assert_eq!(logged(log), expected, "{name} {args}");
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a residue tool gets an adapter; an in-process tool is refused
    /// before anything could be spawned.
    #[test]
    fn only_residue_tools_get_a_cli_adapter() {
        assert!(CliAdapter::for_residue("phux_run").is_ok());
        assert!(CliAdapter::for_residue("phux_doctor").is_ok());
        for in_process in ["phux_ls", "phux_kill", "phux_tag", "phux_snapshot"] {
            let err = CliAdapter::for_residue(in_process).unwrap_err();
            assert!(err.0.contains("runs in-process"), "{in_process}: {}", err.0);
        }
        assert!(CliAdapter::for_residue("phux_not_a_tool").is_err());
    }

    #[tokio::test]
    async fn adapter_enforces_output_and_time_bounds() -> Result<(), std::num::TryFromIntError> {
        let (_dir, adapter, _) = fake::cli(&format!(
            "exec dd if=/dev/zero bs={} count=1\n",
            STDOUT_LIMIT + 1
        ));
        let err = adapter.run(["ls"], DEFAULT_CALL_TIMEOUT).await.unwrap_err();
        assert!(err.0.contains("stdout exceeded"));

        let (_dir, sleeper, _) = fake::cli("exec sleep 1\n");
        let soon = Duration::from_millis(10);
        assert!(sleeper.run(["ls"], soon).await.is_err());
        let long = "x".repeat(usize::try_from(words::LIMIT)?);
        assert!(sleeper.run([long], DEFAULT_CALL_TIMEOUT).await.is_err());
        Ok(())
    }

    /// A failing `phux run` command is a successful tool call carrying a
    /// nonzero `exit_code`; the document must not be replaced by stderr.
    #[tokio::test]
    async fn mirrored_exit_keeps_the_document_a_failing_command_printed() -> Result<(), ToolError> {
        let (_dir, adapter, _) = fake::scripted(r#"{"schema_version":1,"exit_code":3}"#, "", 3);
        let argv = ["run"];

        let value = adapter
            .run_json_mirrored_exit(argv, DEFAULT_CALL_TIMEOUT)
            .await?;
        assert_eq!(value, json!({ "schema_version": 1, "exit_code": 3 }));

        assert!(adapter.run(argv, DEFAULT_CALL_TIMEOUT).await.is_err());
        Ok(())
    }

    /// A nonzero exit with no document reports the stderr prose, not a
    /// "malformed JSON" complaint.
    #[tokio::test]
    async fn mirrored_exit_still_reports_stderr_when_there_is_no_document() {
        let (_dir, adapter, _) = fake::scripted("", "phux: no server at /tmp/x\n", 1);
        let err = adapter
            .run_json_mirrored_exit(["run"], DEFAULT_CALL_TIMEOUT)
            .await
            .unwrap_err();
        assert_eq!(err.0, "phux: no server at /tmp/x");
    }

    #[test]
    fn strict_argument_parsers_reject_wrong_shapes_and_bounds() {
        assert!(strict_object(&json!({ "x": 1 }), &["x"], &["x"]).is_ok());
        assert!(strict_object(&json!({ "extra": 1 }), &[], &[]).is_err());
        assert!(bounded_string(&json!({}), "x", true).is_err());
        assert!(bounded_strings(&json!({ "x": [1] }), "x", true).is_err());
    }
}
