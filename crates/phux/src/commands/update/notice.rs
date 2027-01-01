//! The one line the terminal UI shows of a newer phux. It asks this program
//! for it now and then, and this program decides whether anybody may look,
//! whether it is time to, and whether it was said before.

use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use phux_config::machine_policy::MachinePolicy;
use serde::{Deserialize, Serialize};

use super::{Plan, UpdateEnv, UpdateError, UpdateOpts, release, resolve_plan, signature, source};

/// Every terminal UI of a person together looks no more often than this.
const EVERY: Duration = Duration::from_hours(6);

/// In the state directory.
const CACHE_FILE: &str = "update-check.json";

const OPT_OUT_ENV: &str = "PHUX_NO_UPDATE_CHECK";

/// When it was last looked, by which phux, and what was said then.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Looked {
    checked_at: u64,
    current: String,
    notified: Option<String>,
}

/// Print the line, or nothing. Nobody asked, so nothing is said of a failure.
pub(super) fn say() -> ExitCode {
    let path = phux_config::instance::state_dir().join(CACHE_FILE);
    if may_look()
        && let Some(line) = news(&path, now(), look)
    {
        outln!("{line}");
    }
    ExitCode::SUCCESS
}

fn may_look() -> bool {
    let opted_out = std::env::var_os(OPT_OUT_ENV).is_some_and(|value| !value.is_empty());
    !opted_out
        && !phux_config::instance::is_dev_build()
        && phux_config::loader::load().is_ok_and(|config| config.update.check)
        && MachinePolicy::read().allows_update_check()
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}

/// A newer phux, and the command that installs it.
struct Newer {
    version: String,
    command: String,
}

fn look() -> Option<Newer> {
    let install = source::detect(&source::Probe::from_process().ok()?);
    let command = install.native_command();
    // A build in some directory is replaced by who built it.
    if command.is_none() && super::Refusal::of(install.source).is_some() {
        return None;
    }
    let plan = published(install).ok()?;
    plan.update_available().then(|| Newer {
        version: plan.target_label(),
        // It prints a way of several steps.
        command: command
            .filter(|command| !command.contains('\n'))
            .unwrap_or_else(|| "phux update".to_owned()),
    })
}

fn published(install: source::Install) -> Result<Plan, UpdateError> {
    let env = UpdateEnv {
        releases: &release::NetworkReleaseSource::new(true),
        handoff: &|_| Vec::new(),
        progress: &|_| {},
        install: install.clone(),
        installed: super::own_build()?,
        release_keys: signature::RELEASE_KEYS,
        server_bundle: None,
        desktop: None,
    };
    let opts = UpdateOpts {
        check: true,
        ..UpdateOpts::default()
    };
    resolve_plan(&opts, &env, install, release::current_version()?)
}

/// The line for what `look` finds, when it is time to look and this version
/// was not spoken of yet. A look that failed counts as one.
fn news(path: &Path, now: u64, look: impl FnOnce() -> Option<Newer>) -> Option<String> {
    let had = std::fs::read(path).ok();
    let had = had.and_then(|text| serde_json::from_slice::<Looked>(&text).ok());
    let had = had.unwrap_or_default();
    let current = env!("CARGO_PKG_VERSION");
    // A clock that was set back does not keep it from looking.
    let since = now.checked_sub(had.checked_at);
    if had.current == current && since.is_some_and(|since| since < EVERY.as_secs()) {
        return None;
    }
    let found = look();
    let told = found.as_ref().map(|newer| newer.version.clone());
    let is_news = told.is_some() && told != had.notified;
    let looked = Looked {
        checked_at: now,
        current: current.to_owned(),
        notified: told.or(had.notified),
    };
    // Without a note of it, it would be said and asked for each time.
    std::fs::write(path, serde_json::to_vec(&looked).ok()?).ok()?;
    let newer = found.filter(|_| is_news)?;
    Some(format!("phux {} is out: {}", newer.version, newer.command))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[expect(clippy::unnecessary_wraps, reason = "what a look gives")]
    fn finds(version: &str) -> Option<Newer> {
        Some(Newer {
            version: version.to_owned(),
            command: "phux update".to_owned(),
        })
    }

    #[test]
    fn a_newer_phux_is_spoken_of_once() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(CACHE_FILE);
        let six = EVERY.as_secs();
        let start = 1_000_000;
        let first = news(&path, start, || finds("9.0.0"));
        assert_eq!(first.as_deref(), Some("phux 9.0.0 is out: phux update"));
        // Not even looked for.
        assert_eq!(news(&path, start + six - 1, || panic!("too soon")), None);
        assert_eq!(news(&path, start + six, || finds("9.0.0")), None);
        // GitHub did not answer, which forgets nothing and is not tried anew.
        assert_eq!(news(&path, start + 2 * six, || None), None);
        assert_eq!(
            news(&path, start + 2 * six + 1, || panic!("too soon")),
            None
        );
        assert_eq!(news(&path, start + 3 * six, || finds("9.0.0")), None);
        assert!(news(&path, start + 4 * six, || finds("9.0.1")).is_some());
        Ok(())
    }

    #[test]
    fn a_directory_that_takes_no_note_hears_nothing() {
        let path = Path::new("/dev/null/no").join(CACHE_FILE);
        assert_eq!(news(&path, 1, || finds("9.0.0")), None);
    }
}
