//! Explicit, bounded, test-only native observation schedules.
use std::collections::HashSet;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Plan {
    pub output: PathBuf,
    pub quit_after_ms: u64,
    pub captures: Vec<Capture>,
    #[serde(default)]
    pub position: Option<[u16; 2]>,
    #[serde(default)]
    pub resizes: Vec<Resize>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Capture {
    pub at_ms: u64,
    pub name: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Resize {
    pub at_ms: u64,
    pub size: [u32; 2],
}

impl Plan {
    pub(super) fn read(path: &Path) -> Result<Self, String> {
        if !path.is_absolute() {
            return Err("qualification schedule must be an absolute file".into());
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .map_err(|e| e.to_string())?
            .take(32_769)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() > 32_768 {
            return Err("qualification schedule exceeds 32 KiB".into());
        }
        let plan: Self = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        plan.validate()?;
        Ok(plan)
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        if !self.output.is_absolute() || !(1_000..=120_000).contains(&self.quit_after_ms) {
            return Err(
                "qualification needs an absolute new output directory and a 1–120 s deadline"
                    .into(),
            );
        }
        if !(1..=32).contains(&self.captures.len()) || self.resizes.len() > 8 {
            return Err("qualification permits 1–32 captures and at most 8 resizes".into());
        }
        self.validate_captures()?;
        for resize in &self.resizes {
            self.validate_time(resize.at_ms)?;
            if !(640..=2560).contains(&resize.size[0]) || !(360..=1600).contains(&resize.size[1]) {
                return Err("qualification resize is outside 640x360–2560x1600 points".into());
            }
        }
        Ok(())
    }

    fn validate_captures(&self) -> Result<(), String> {
        let mut names = HashSet::new();
        for capture in &self.captures {
            self.validate_time(capture.at_ms)?;
            let safe = capture
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-');
            if capture.name.is_empty()
                || capture.name.len() > 48
                || !safe
                || !names.insert(&capture.name)
            {
                return Err(
                    "capture names must be unique 1–48 byte ASCII alphanumeric/hyphen components"
                        .into(),
                );
            }
        }
        Ok(())
    }

    fn validate_time(&self, at: u64) -> Result<(), String> {
        if at > self.quit_after_ms.saturating_sub(500) {
            return Err("qualification actions must leave 500 ms before orderly quit".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> Plan {
        Plan {
            output: PathBuf::from("/tmp/native-evidence"),
            quit_after_ms: 2000,
            captures: vec![Capture {
                at_ms: 1000,
                name: "drawn".into(),
            }],
            position: None,
            resizes: vec![],
        }
    }

    #[test]
    fn native_plan_rejects_unbounded_deadlines_actions_and_paths() {
        let mut p = plan();
        assert!(p.validate().is_ok());
        p.quit_after_ms = 120_001;
        assert!(p.validate().is_err());
        p = plan();
        p.output = PathBuf::from("relative");
        assert!(p.validate().is_err());
        p = plan();
        p.captures[0].at_ms = 1501;
        assert!(p.validate().is_err());
        p = plan();
        p.captures = vec![p.captures[0].clone(); 33];
        assert!(p.validate().is_err());
    }

    #[test]
    fn native_plan_rejects_duplicate_and_escaping_names_and_oversize_windows() {
        for name in ["", "../escape", "with/slash", "é"] {
            let mut p = plan();
            p.captures[0].name = name.into();
            assert!(p.validate().is_err());
        }
        let mut p = plan();
        p.captures.push(p.captures[0].clone());
        assert!(p.validate().is_err());
        p = plan();
        p.resizes.push(Resize {
            at_ms: 1000,
            size: [3000, 700],
        });
        assert!(p.validate().is_err());
        p.resizes[0].size = [900, 600];
        assert!(p.validate().is_ok());
    }

    #[test]
    fn native_plan_rejects_unknown_fields_and_large_files() {
        assert!(
            serde_json::from_str::<Plan>(
                r#"{"output":"/tmp/a","quit_after_ms":2000,"captures":[],"input":true}"#
            )
            .is_err()
        );
        let dir = tempfile::tempdir().unwrap_or_else(|e| unreachable!("{e}"));
        let file = dir.path().join("plan.json");
        assert!(std::fs::write(&file, vec![b' '; 32_769]).is_ok());
        assert!(Plan::read(&file).is_err());
    }
}
