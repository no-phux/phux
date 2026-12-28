//! The owned simulator: choosing, creating, settling, and launching on it.

use std::collections::BTreeSet;
use std::fs;
use std::hash::{BuildHasher as _, RandomState};
use std::io::Write as _;
use std::path::PathBuf;

use anyhow::{Context as _, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

use super::lane::{
    Lane, MARKER, QUERY_ATTEMPTS, Stalled, XCRUN, copy_private, is_uuid, marker_command, text,
};
use super::reports::SESSION;

/// The data-container lookup: tries, of this many seconds each.
pub(crate) const CONTAINER_ATTEMPTS: u32 = 3;
pub(crate) const CONTAINER_TIMEOUT: u64 = 60;
/// Settle for at most this long, until this many prompt answers in a row.
pub(crate) const SETTLE_BUDGET: f64 = 300.0;
const SETTLE_STREAK: usize = 3;
// Three fast replies can fit between two first-boot stalls. Before pairing,
// observe prompt replies across a full initial enrollment window.
pub(crate) const INSTALLED_WINDOW: f64 = 15.0;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DeviceType {
    identifier: String,
    name: String,
    product_family: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Runtime {
    identifier: String,
    version: String,
    #[serde(default)]
    is_available: bool,
    #[serde(default)]
    supported_device_types: Vec<DeviceType>,
}

/// Per-attempt cap of the first, cold `simctl list runtimes` query.
pub(crate) const COLD_QUERY_SECS: u64 = 60;

/// `simctl list runtimes|devicetypes -j`.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Lists {
    runtimes: Vec<Runtime>,
    devicetypes: Vec<DeviceType>,
}

/// An available iOS >= 26 runtime's version.
fn ios_version(runtime: &Runtime) -> Option<[u32; 3]> {
    let ios = runtime.is_available && runtime.identifier.contains(".iOS-");
    let mut parts = [0; 3];
    for (slot, part) in parts.iter_mut().zip(runtime.version.split('.')) {
        *slot = part.parse().ok()?;
    }
    Some(parts).filter(|v| ios && *v >= [26, 0, 0])
}

/// The oldest available iOS >= 26 runtime with an iPhone it advertises
/// (iPhone 17 first): runtime-supported IDs, never a name guessed from the OS.
pub(crate) fn simulator_pair(runtimes: &[Runtime], types: &[DeviceType]) -> Result<[String; 2]> {
    let phone = |d: &&DeviceType| d.product_family.as_deref() == Some("iPhone");
    let phones: BTreeSet<&str> = types.iter().filter(phone).map(|d| &*d.identifier).collect();
    let version = |r| Some((ios_version(r)?, r));
    let mut available: Vec<_> = runtimes.iter().filter_map(version).collect();
    available.sort_by_key(|(version, _)| *version);
    for (_, runtime) in available {
        let devices = runtime.supported_device_types.iter();
        let compatible = devices.filter(|d| phones.contains(&*d.identifier));
        if let Some(device) = compatible.min_by_key(|d| (d.name != "iPhone 17", &d.name)) {
            return Ok([runtime.identifier.clone(), device.identifier.clone()]);
        }
    }
    bail!("no available iOS >=26 runtime with an advertised compatible iPhone")
}

impl Lane {
    /// Create, boot and install before pairing. Only this UUID may be deleted.
    pub(crate) fn create_simulator(&mut self) -> Result<()> {
        // The first cold CoreSimulator query on a fresh runner keeps warming
        // across retries: hosted runners answered after 31-53s in total, and
        // one never answered within 3 x 30s. It gets 3 x 60s; once it has
        // answered, the service is warm and later queries keep 30s.
        let runtimes: Lists = serde_json::from_str(&self.simctl_with(
            &["list", "runtimes", "-j"],
            COLD_QUERY_SECS,
            QUERY_ATTEMPTS,
        )?)?;
        let types: Lists = serde_json::from_str(&self.simctl_with(
            &["list", "devicetypes", "-j"],
            30,
            QUERY_ATTEMPTS,
        )?)?;
        let [runtime, device] = simulator_pair(&runtimes.runtimes, &types.devicetypes)?;
        let suffix = RandomState::new().hash_one(std::process::id()) & 0xffff_ffff_ffff;
        let name = format!("Rune qualification {suffix:012x}");
        let create = [
            XCRUN.to_owned(),
            "simctl".to_owned(),
            "create".to_owned(),
            name,
            device.clone(),
            runtime.clone(),
        ];
        self.run_with(&create, 30, None, |lane, created| {
            let udid = created.trim().to_lowercase();
            ensure!(is_uuid(&udid), "simctl create returned no simulator UUID");
            lane.udid = Some(udid);
            Ok(())
        })?;
        let udid = self.owned()?;
        let record = json!({"udid": udid, "runtime": runtime, "device_type": device});
        let record = serde_json::to_string_pretty(&record)? + "\n";
        fs::write(self.out.join("simulator.json"), record)?;
        // -b boots and waits under one 240s deadline, not a boot call's 30s.
        self.simctl_with(&["bootstatus", &udid, "-b"], 240, 1)?;
        // Installation can take tens of seconds and start another burst of
        // simulator work. Share the original settling budget across both
        // phases; neither the enrollment ticket nor the service is live yet.
        let started = self.host.clock.now();
        self.settle(SETTLE_BUDGET, "settle.json", 0.0)?;
        self.simctl_with(&["install", &udid, &text(&self.app)], 120, 1)?;
        let remaining = SETTLE_BUDGET - (self.host.clock.now() - started);
        if remaining > 0.0 {
            self.settle(remaining, "settle-installed.json", INSTALLED_WINDOW)?;
        }
        Ok(())
    }

    /// Wait, bounded, for a just-booted simulator's first-boot work to drain:
    /// install, launch and launchctl calls can take 20-130s on CI runners
    /// meanwhile. Never fatal; settle.json names a slow phase.
    pub(crate) fn settle(&mut self, budget: f64, report: &str, window: f64) -> Result<bool> {
        let udid = self.owned()?;
        let started = self.host.clock.now();
        let (mut samples, mut streak) = (Vec::new(), 0);
        let mut prompt_since = started;
        let mut settled = false;
        while !settled && self.host.clock.now() - started < budget {
            let asked = self.host.clock.now();
            let answered = match self.simctl(&["spawn", &udid, "launchctl", "list"]) {
                Err(error) if error.is::<Stalled>() => None,
                result => result.map(|_| Some(self.host.clock.now() - asked))?,
            };
            samples.push(answered);
            if streak == 0 {
                prompt_since = asked;
            }
            if answered.is_none_or(|seconds| seconds > 2.0) {
                streak = 0;
            } else {
                streak += 1;
            }
            settled = streak >= SETTLE_STREAK && self.host.clock.now() - prompt_since >= window;
            if !settled {
                self.host.clock.sleep(1.0);
            }
        }
        let elapsed = self.host.clock.now() - started;
        let record = json!({"settled": settled, "elapsed_seconds": elapsed,
            "budget_seconds": budget, "window_seconds": window, "query_seconds": samples});
        fs::write(self.out.join(report), record.to_string() + "\n")?;
        if !settled {
            let last = &samples[samples.len().saturating_sub(SETTLE_STREAK)..];
            let note = format!("simulator {udid} still slow after {elapsed:.0}s");
            let mut stderr = std::io::stderr();
            writeln!(stderr, "{note} (last queries: {last:?}); continuing")?;
        }
        Ok(settled)
    }

    /// The app's PID from `simctl launch` output.
    pub(crate) fn launched_pid(&self, output: &str) -> Option<u32> {
        let prefix = format!("{}: ", self.bundle_id);
        let pid = |line: &str| line.strip_prefix(&prefix)?.parse().ok();
        output.lines().find_map(pid)
    }

    /// Launch the installed app with its private connection document.
    pub(crate) fn launch(&mut self, configuration: &Value) -> Result<u32> {
        let (udid, bundle) = (self.owned()?, self.bundle_id.clone());
        // Resolved once, before launch; after install this has outlasted 30s.
        let lookup = ["get_app_container", &udid, &bundle, "data"];
        let found = self.simctl_with(&lookup, CONTAINER_TIMEOUT, CONTAINER_ATTEMPTS)?;
        let container = PathBuf::from(found.trim());
        if !container.is_absolute() || !container.is_dir() {
            bail!("simctl returned no existing absolute app data container");
        }
        let documents = container.join("Documents");
        if !documents.is_dir() {
            fs::create_dir(&documents)?;
        }
        let secret = documents.join("qualification-connection.json");
        if self.line_two {
            super::lane::remove(&documents.join("blood-terminal.json"))?;
            super::lane::remove(&documents.join("blood-terminal.png"))?;
        }
        self.documents = Some(documents);
        copy_private(&secret, serde_json::to_string(configuration)?.as_bytes())?;
        self.diagnostic_prefixes.push("");
        // A fresh install has no process to terminate first; cold launch on a
        // loaded runner has outlasted 60s.
        let input = marker_command(MARKER);
        #[rustfmt::skip]
        let launch = [
            "launch", &udid, &bundle,
            "--qualification-configuration", "qualification-connection.json",
            "--qualification-session", SESSION, "--qualification-input", &input,
            "--qualification-marker", MARKER,
        ];
        let mut launch = launch.to_vec();
        if self.line_two {
            launch.push("--qualification-blood");
        }
        let output = self.simctl_with(&launch, 120, 1)?;
        let pid = self.launched_pid(&output);
        let pid = pid.with_context(|| format!("simctl returned no app PID: {output}"))?;
        self.diagnostic_pid = Some(pid);
        Ok(pid)
    }

    /// Launch the installed simulator app for the independent `OpenCode`
    /// journey: the app's private lab config is on, and the probe gets the
    /// exact agent, prompt and `OpenCode` mode. The terminal launch is unchanged.
    pub(crate) fn launch_opencode(
        &mut self,
        configuration: &Value,
        agent: &str,
        prompt: &str,
        question: &str,
    ) -> Result<u32> {
        let (udid, bundle) = (self.owned()?, self.bundle_id.clone());
        let lookup = ["get_app_container", &udid, &bundle, "data"];
        let found = self.simctl_with(&lookup, CONTAINER_TIMEOUT, CONTAINER_ATTEMPTS)?;
        let container = PathBuf::from(found.trim());
        if !container.is_absolute() || !container.is_dir() {
            bail!("simctl returned no existing absolute app data container");
        }
        let documents = container.join("Documents");
        if !documents.is_dir() {
            fs::create_dir(&documents)?;
        }
        let config = container.join("Library/Application Support/phux");
        fs::create_dir_all(&config)?;
        fs::write(
            config.join("config.toml"),
            "[labs]\nopencode-timeline = true\n",
        )?;
        let secret = documents.join("qualification-connection.json");
        self.documents = Some(documents);
        copy_private(&secret, serde_json::to_string(configuration)?.as_bytes())?;
        self.diagnostic_prefixes.push("");
        #[rustfmt::skip]
        let launch = [
            "launch", &udid, &bundle,
            "--qualification-configuration", "qualification-connection.json",
            "--qualification-session", SESSION,
            "--qualification-opencode", prompt,
            "--qualification-opencode-question", question,
            "--qualification-opencode-agent", agent,
        ];
        let output = self.simctl_with(&launch, 120, 1)?;
        let pid = self.launched_pid(&output);
        let pid = pid.with_context(|| format!("simctl returned no app PID: {output}"))?;
        self.diagnostic_pid = Some(pid);
        Ok(pid)
    }
}
