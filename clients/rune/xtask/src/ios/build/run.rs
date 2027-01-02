//! Logged, bounded tool runs, and the file steps the drivers share.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{Read as _, Seek as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use sha2::{Digest as _, Sha256};

use super::tailnet::{self, Payload};
use crate::paths;

/// A child's whole environment.
pub(crate) type Env = BTreeMap<String, String>;

/// One command-line argument: text or a path.
pub(crate) trait Arg {
    fn arg(&self) -> String;
}

impl<T: AsRef<OsStr> + ?Sized> Arg for T {
    fn arg(&self) -> String {
        self.as_ref().to_string_lossy().into_owned()
    }
}

/// `line`'s words, each `{}` replaced by the next of `args` (an empty
/// value leaves its word out).
pub(crate) fn cmd(line: &str, args: &[&dyn Arg]) -> Vec<String> {
    let mut args = args.iter().map(|arg| arg.arg());
    let mut word = |w: &str| {
        if w == "{}" {
            args.next()
        } else {
            Some(w.into())
        }
    };
    let words = line.split_whitespace().filter_map(&mut word);
    words.filter(|word| !word.is_empty()).collect()
}

/// One run, logged as `out/NAME.command.json`, `NAME.log` (stdout) and
/// `NAME.stderr.log`. It returns stdout, and stderr unless `stdout_only`.
#[derive(Debug)]
pub(crate) struct Step<'a> {
    pub name: &'a str,
    pub command: Vec<String>,
    pub env: &'a Env,
    pub out: &'a Path,
    pub timeout: u64,
    pub stdout_only: bool,
}

/// The checkout the build reads.
#[derive(Debug, Clone)]
pub(crate) struct Layout {
    pub repo: PathBuf,
    pub rune: PathBuf,
    pub ios: PathBuf,
}

/// Where the drivers reach the outside world; tests answer in its place.
pub(crate) trait Host: Sized {
    fn run(&mut self, step: Step<'_>) -> Result<String>;

    fn layout(&self) -> Layout {
        let (repo, rune, ios) = (paths::repo(), paths::rune(), paths::ios());
        Layout { repo, rune, ios }
    }

    /// At most `limit` bytes from an HTTPS `url`. curl writes them to a file
    /// of its own: only there does it empty the half that a cut try left,
    /// and in its stdout that half stays in front of the next answer.
    fn fetch(&mut self, url: &str, limit: u64) -> Result<Vec<u8>> {
        let kept = tempfile::NamedTempFile::new()?;
        let line = "/usr/bin/curl -fsSL --retry 3 --retry-all-errors --proto =https --max-time 120 --max-filesize {} -o {} {}";
        let command = cmd(line, &[&limit.to_string(), &kept.path(), &url]);
        capture(&command, None, 150)?;
        Ok(fs::read(kept.path())?)
    }

    fn apple_environment(&mut self) -> Result<Env> {
        apple_environment()
    }

    fn tailnet(&mut self, out: &Path, env: &Env, sim: bool, release: bool) -> Result<Payload> {
        tailnet::prepare(self, out, env, sim, release)
    }
}

/// The real tools, run from the repository root.
#[derive(Debug)]
pub(crate) struct Checkout;

impl Host for Checkout {
    fn run(&mut self, step: Step<'_>) -> Result<String> {
        let file = |suffix: &str| step.out.join(format!("{}{suffix}", step.name));
        write_json(&file(".command.json"), &step.command)?;
        let (log, errors) = (file(".log"), file(".stderr.log"));
        let (program, args) = step.command.split_first().context("empty command")?;
        let mut command = Command::new(program);
        command
            .args(args)
            .env_clear()
            .envs(step.env)
            .current_dir(paths::repo());
        command
            .stdout(File::create(&log)?)
            .stderr(File::create(&errors)?);
        let mut child = command
            .stdin(Stdio::null())
            .spawn()
            .context(program.clone())?;
        let status = wait(&mut child, step.timeout).context(step.name.to_owned())?;
        if !status.success() {
            bail!("{} failed ({status}); see {}", step.name, errors.display());
        }
        let mut output = String::from_utf8_lossy(&fs::read(&log)?).into_owned();
        if !step.stdout_only {
            output += &String::from_utf8_lossy(&fs::read(&errors)?);
        }
        Ok(output)
    }
}

/// Wait at most `timeout` seconds; past it, kill and reap this child.
pub(crate) fn wait(child: &mut Child, timeout: u64) -> Result<ExitStatus> {
    let deadline = Instant::now() + Duration::from_secs(timeout);
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
    bail!("timed out after {timeout} seconds")
}

fn rewound(mut file: File) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    file.rewind()?;
    file.read_to_end(&mut data)?;
    Ok(data)
}

/// Run `command` (in `env`, or this process's) and return its stdout; a
/// failure carries its stderr.
pub(crate) fn capture(command: &[String], env: Option<&Env>, timeout: u64) -> Result<Vec<u8>> {
    let (program, args) = command.split_first().context("empty command")?;
    let (stdout, stderr) = (tempfile::tempfile()?, tempfile::tempfile()?);
    let mut child = Command::new(program);
    child
        .args(args)
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?);
    if let Some(env) = env {
        child.env_clear().envs(env);
    }
    let mut child = child
        .stdin(Stdio::null())
        .spawn()
        .context(program.clone())?;
    let status = wait(&mut child, timeout).context(program.clone())?;
    if !status.success() {
        let detail = String::from_utf8_lossy(&rewound(stderr)?).trim().to_owned();
        bail!("{program} failed ({status}): {detail}");
    }
    rewound(stdout)
}

/// What `dev/lib/apple-toolchain-env.sh` sets up: PHUX_* never reaches it.
pub(crate) fn apple_environment() -> Result<Env> {
    let mut env: Env = std::env::vars_os()
        .map(|(k, v)| (k.arg(), v.arg()))
        .collect();
    env.retain(|key, _| !key.starts_with("PHUX_"));
    // Compiler/cache helpers bind Unix sockets under TMPDIR. Evidence paths
    // can exceed macOS's socket length limit; build outputs still stay in out.
    env.insert("TMPDIR".into(), "/tmp".into());
    let script = paths::repo().join("dev/lib/apple-toolchain-env.sh");
    let source = "source \"$1\"; env -0";
    let command = cmd("/bin/bash -ec {} apple-env {}", &[&source, &script]);
    let output = capture(&command, Some(&env), 30)?;
    let pair = |item: &[u8]| {
        let (key, value) = std::str::from_utf8(item).ok()?.split_once('=')?;
        Some((key.to_owned(), value.to_owned()))
    };
    Ok(output.split(|byte| *byte == 0).filter_map(pair).collect())
}

pub(crate) fn write_json(path: &Path, value: &impl serde::Serialize) -> Result<()> {
    let text = serde_json::to_string_pretty(value)? + "\n";
    fs::write(path, text).context(path.display().to_string())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .concat()
}

pub(crate) fn sha256(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

/// The entries of `dir` whose names match, sorted; none if it is absent.
pub(crate) fn glob(dir: &Path, matches: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    let name = |path: &PathBuf| {
        path.file_name()
            .and_then(OsStr::to_str)
            .is_some_and(&matches)
    };
    let mut found: Vec<PathBuf> = entries.map(|entry| entry.path()).filter(name).collect();
    found.sort();
    found
}

/// Everything below `root`, sorted, without following links.
pub(crate) fn walk(root: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(root).context(root.display().to_string())? {
        let path = entry?.path();
        if path.is_dir() && !path.is_symlink() {
            found.extend(walk(&path)?);
        }
        found.push(path);
    }
    found.sort();
    Ok(found)
}

/// Copy the file or tree `from` to `to`, leaving out entries named in `skip`.
pub(crate) fn copy(from: &Path, to: &Path, skip: &[&str]) -> Result<()> {
    if !from.is_dir() {
        fs::copy(from, to).context(from.display().to_string())?;
        return Ok(());
    }
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let name = entry?.file_name();
        if !skip.iter().any(|skipped| name == *skipped) {
            copy(&from.join(&name), &to.join(&name), skip)?;
        }
    }
    Ok(())
}

/// Copy a file or a tree into `dir`, under its own name.
pub(crate) fn copy_into(from: &Path, dir: &Path) -> Result<()> {
    copy(
        from,
        &dir.join(from.file_name().context("no file name")?),
        &[],
    )
}

/// Remove a derived directory of ours, if a previous run left one.
pub(crate) fn clear(dir: &Path) -> Result<()> {
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    Ok(())
}
