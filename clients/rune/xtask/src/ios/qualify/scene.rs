//! Driving the running app: collecting its reports, the real `UIKit` scene's
//! background/foreground cycle, the Liquid Glass step, and the relaunch that
//! must reconnect from the saved identity alone.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use serde_json::Value;

use super::lane::{Lane, MARKER, QUERY_ATTEMPTS, marker_command, remove, strings, text};
use super::reader::{READER_SIGNAL, validate_reader};
use super::reports::{GLASS_SIGNAL, INPUT_GATE, PASTE_SIGNAL, SESSION, Scene, input_gate_reason};
use super::reports::{require, validate_cycle, validate_glass, validate_report, validate_tree};

/// Tries of bringing the running app forward.
const FOREGROUND_ATTEMPTS: u32 = 2;

/// What Blood's view on the phone shows, in the order the app gets there.
pub(super) const HAND_PICTURES: [&str; 4] = [
    "ios-hand-list",
    "ios-hand",
    "ios-hand-small",
    "ios-hand-small-list",
];

fn json(path: &Path) -> Result<Value> {
    let data = fs::read(path)?;
    serde_json::from_slice(&data).context(format!("malformed {}", path.display()))
}

impl Lane {
    /// Poll for `path` within `seconds` while the app and server live:
    /// whether it appeared.
    fn wait_for(&mut self, path: &Path, pid: u32, seconds: f64) -> Result<bool> {
        let deadline = self.host.clock.now() + seconds;
        while !path.is_file() {
            if self.host.clock.now() >= deadline {
                return Ok(false);
            }
            self.require_alive(pid)?;
            self.host.clock.sleep(0.5);
        }
        Ok(true)
    }

    fn await_file(&mut self, path: &Path, pid: u32, message: &str) -> Result<()> {
        ensure!(self.wait_for(path, pid, 30.0)?, "{message}");
        Ok(())
    }

    pub(crate) fn await_scene_report(&mut self, path: &Path, pid: u32, why: &str) -> Result<Value> {
        self.await_file(path, pid, why)?;
        json(path)
    }

    pub(crate) fn documents(&self) -> Result<PathBuf> {
        let documents = self.documents.clone();
        documents.context("app data container was not resolved before launch")
    }

    /// Collect, keep and validate one process's report and tree, then its
    /// screenshots around a real OS lifecycle cycle.
    pub(crate) fn collect_report(&mut self, pid: u32, resumed: bool) -> Result<Value> {
        let prefix = if resumed { "resume-" } else { "" };
        let documents = self.documents()?;
        if self.line_two && !resumed {
            self.hand(&documents, pid)?;
        }
        let source = documents.join("rune-qualification.json");
        if !self.wait_for(&source, pid, 90.0)? {
            let reason = input_gate_reason(&documents);
            bail!("native qualification report not written within 90s{reason}");
        }
        let kept = self.out.join(format!("{prefix}rune-qualification.json"));
        fs::copy(&source, &kept)?;
        let report = json(&kept)?;
        validate_report(&report, &self.transport, resumed, self.line_two)?;
        let tree = self.out.join(format!("{prefix}rune-tree.json"));
        fs::copy(documents.join("rune-tree.json"), &tree)?;
        let marker = if resumed {
            format!("{MARKER}_RESUMED")
        } else {
            MARKER.to_owned()
        };
        validate_tree(&json(&tree)?, &report, &marker)?;
        self.require_alive(pid)?;
        self.screenshot(&format!("{prefix}ios-system-keyboard.png"))?;
        self.cycle_scene(&documents, pid, prefix)?;
        self.host.clock.sleep(3.0);
        self.require_alive(pid)?;
        self.screenshot(&format!("{prefix}ios-native.png"))?;
        self.diagnostic_reports.insert(prefix);
        Ok(report)
    }

    /// phux itself on the phone, drawn by Blood. The app goes on once its
    /// report is taken away, so the picture still shows it. It writes the last
    /// one only when it has typed, copied and scrolled.
    pub(super) fn hand(&mut self, documents: &Path, pid: u32) -> Result<()> {
        let source = documents.join("hand.json");
        for (at, name) in HAND_PICTURES.iter().enumerate() {
            if !self.wait_for(&source, pid, 180.0)? {
                // Where it hangs, if it does.
                let stacks = text(&self.out.join("ios-hand-stacks.txt"));
                let sample = strings(["/usr/bin/sample", &pid.to_string(), "1", "-file", &stacks]);
                if let Err(error) = self.quiet(&sample, None, 60) {
                    eprintln!("no stacks of the app: {error:#}");
                }
                bail!("phux on the phone did not get to {name} within 180s");
            }
            let proof = json(&source)?;
            let last = at + 1 == HAND_PICTURES.len();
            ensure!(
                proof["schema"] == 1 && proof["shown"] == *name && proof["last"] == last,
                "phux on the phone skipped {name}: {proof}"
            );
            self.screenshot(&format!("{name}.png"))?;
            remove(&source)?;
        }
        Ok(())
    }

    /// Home is already running and Home twice is still Home. Retry only
    /// a stalled host command; callers still require fresh app receipts.
    pub(crate) fn show_home(&mut self) -> Result<()> {
        let udid = self.owned()?;
        let home = ["launch", &udid, "com.apple.springboard"];
        self.simctl_with(&home, 30, QUERY_ATTEMPTS)?;
        Ok(())
    }

    /// Drive the actual `UIKit` scene to background and foreground on the
    /// owned simulator; an in-app state toggle is not OS lifecycle evidence.
    pub(crate) fn cycle_scene(&mut self, documents: &Path, pid: u32, prefix: &str) -> Result<()> {
        let (udid, bundle) = (self.owned()?, self.bundle_id.clone());
        let out = self.out.clone();
        let keep = |name: &str, data: &[u8]| fs::write(out.join(prefix.to_owned() + name), data);
        let background = documents.join("rune-background.json");
        remove(&background)?;
        self.show_home()?;
        let acknowledged = "native scene did not acknowledge OS backgrounding";
        self.await_file(&background, pid, acknowledged)?;
        let background_data = fs::read(&background)?;
        let receipt = Scene::parse(&background_data)?;
        receipt.background_frames()?;
        let marker = receipt.foreground_marker()?;
        keep("rune-background.json", &background_data)?;
        self.require_alive(pid)?;
        let lifecycle = documents.join("rune-lifecycle.json");
        let foreground = documents.join("rune-foreground.json");
        remove(&lifecycle)?;
        remove(&foreground)?;
        // On a loaded runner this command hung for 30s although the app had
        // come forward and taken input. The app is running, so a second one
        // only brings it forward again; the receipts below prove the rest.
        self.simctl_with(&["launch", &udid, &bundle], 30, FOREGROUND_ATTEMPTS)?;
        let input = "no native terminal input after foregrounding";
        self.await_file(&foreground, pid, input)?;
        let ready = fs::read(&foreground)?;
        let submission = Scene::parse(&ready)?;
        let native = submission.input_through_native == Some(true);
        if submission.foreground_marker()? != marker || !native {
            bail!("no native input for this background transition");
        }
        keep("rune-foreground.json", &ready)?;
        let fresh = "no presented frame with fresh post-resume output";
        self.await_file(&lifecycle, pid, fresh)?;
        let resumed = fs::read(&lifecycle)?;
        validate_cycle(&receipt, &Scene::parse(&resumed)?)?;
        keep("rune-lifecycle.json", &resumed)?;
        Ok(())
    }

    /// Post the paste signal: the app presses the key bar's Paste for one
    /// line, which the shell runs, then for two, which wait for a yes.
    pub(crate) fn qualify_paste(&mut self, pid: u32) -> Result<()> {
        let source = self.documents()?.join("rune-paste.json");
        remove(&source)?;
        let udid = self.owned()?;
        self.simctl(&["spawn", &udid, "notifyutil", "-p", PASTE_SIGNAL])?;
        let paste = self.await_scene_report(&source, pid, "pasting was not qualified")?;
        fs::copy(&source, self.out.join("rune-paste.json"))?;
        let expected = serde_json::json!({"schema": 1, "line": "PASTE_ONE", "question": "Paste 2 lines?",
            "lines": "PASTE_TWO"});
        require(&paste, &expected, "paste qualification")?;
        self.screenshot("ios-paste.png")?;
        Ok(())
    }

    /// Post the glass signal inside the owned simulator: the app's probe
    /// records the top bar's glass controls, taps the real back button, and
    /// reports once Sessions hid that bar's glass and showed its own dock.
    pub(crate) fn qualify_glass(&mut self, pid: u32) -> Result<Value> {
        let source = self.documents()?.join("rune-glass.json");
        remove(&source)?;
        let udid = self.owned()?;
        self.simctl(&["spawn", &udid, "notifyutil", "-p", GLASS_SIGNAL])?;
        let missing = "native Liquid Glass controls were not qualified";
        let glass = self.await_scene_report(&source, pid, missing)?;
        fs::copy(&source, self.out.join("rune-glass.json"))?;
        validate_glass(&glass, self.line_two)?;
        // The page's entrance settles before its picture is evidence.
        self.host.clock.sleep(2.0);
        self.require_alive(pid)?;
        self.screenshot("ios-glass-sessions.png")?;
        Ok(glass)
    }

    /// Post the reader signal with Sessions up from the glass step: the
    /// app's probe reads `RuneView.accessibilityElements` there, activates
    /// a row through its element as `VoiceOver`'s double tap does, reads the
    /// terminal that shows, then the Inbox.
    pub(crate) fn qualify_reader(&mut self, pid: u32) -> Result<Value> {
        let source = self.documents()?.join("rune-reader.json");
        remove(&source)?;
        let udid = self.owned()?;
        self.simctl(&["spawn", &udid, "notifyutil", "-p", READER_SIGNAL])?;
        let missing = "Rune's accessibility elements were not qualified";
        let reader = self.await_scene_report(&source, pid, missing)?;
        fs::copy(&source, self.out.join("rune-reader.json"))?;
        validate_reader(&reader, self.line_two)?;
        self.require_alive(pid)?;
        self.screenshot("ios-reader-inbox.png")?;
        Ok(reader)
    }

    /// Relaunch with no ticket or configuration: only saved public
    /// preferences plus the Keychain token and held key may reconnect, as
    /// the same device identity.
    pub(crate) fn resume_identity(&mut self, original: &Value) -> Result<Value> {
        self.finish_connection_diagnostics()?;
        let (udid, bundle) = (self.owned()?, self.bundle_id.clone());
        self.simctl_with(&["terminate", &udid, &bundle], 60, 1)?;
        self.preserve_connection_diagnostics(Some(&[""]), true)?;
        let documents = self.documents()?;
        for name in ["rune-qualification.json", "rune-tree.json", INPUT_GATE] {
            remove(&documents.join(name))?;
        }
        self.diagnostic_prefixes.push("resume-");
        let marker = format!("{MARKER}_RESUMED");
        let input = marker_command(&marker);
        #[rustfmt::skip]
        let launch = [
            "launch", &udid, &bundle, "--qualification-resume", "--qualification-session",
            SESSION, "--qualification-input", &input, "--qualification-marker", &marker,
        ];
        let launched = self.simctl_with(&launch, 120, 1)?;
        let pid = self.launched_pid(&launched);
        let pid = pid.context("simulator did not report the resumed app PID")?;
        self.diagnostic_pid = Some(pid);
        let report = self.collect_report(pid, true)?;
        let same = report.get("key_id") == original.get("key_id");
        ensure!(same, "relaunch did not use the same saved device identity");
        Ok(report)
    }
}
