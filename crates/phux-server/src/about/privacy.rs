//! The macOS privacy grants this server process holds; only the server can
//! answer, since macOS charges every pane's programs to it.
//! Probes never prompt: `TCC.db` for Full Disk Access,
//! `CGPreflightScreenCaptureAccess`, `AXIsProcessTrusted`; on a "no", TCC's
//! own `TCCAccessPreflight` decides (`AXIsProcessTrusted` caches its first
//! answer in a daemon, #2280). Off macOS every status is `unknown`.
//!
//! macOS keeps even that answer for as long as the process lives. So a
//! program that is started for each question ([`anew`]) asks, and is charged to
//! this server as any other. This process answers when that one does not.
//!
//! The probes open a file and ask `tccd`, either of which can block (an
//! endpoint-security agent holding `TCC.db`, a wedged `tccd`), so they run
//! off the event loop under a deadline. A stalled file open has its own
//! single slot so the other two services can still report their status.
//!
//! A grant given later reaches programs started after it for Screen Recording,
//! and for the others maybe only a new server. So the report carries each
//! status at start too (`at_start`).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use tokio::sync::Semaphore;

/// How long the probes may take before the answer is `Unavailable`.
const PROBE_DEADLINE: Duration = Duration::from_secs(3);

/// How long a program that is started to ask may take. Its slowest probe gives
/// up after a second.
const ANEW_WITHIN: Duration = Duration::from_secs(2);

/// The arguments with which phux prints [`here`].
const ASKS: [&str; 3] = ["server", "permissions", "--itself"];

/// One probe at a time: a probe stuck in the kernel or `tccd` keeps its
/// worker, and later requests are refused instead of piling up threads.
static PROBE_WORKER: Semaphore = Semaphore::const_new(1);

/// What macOS lets this server do, as [`report`] words it.
pub(crate) async fn status() -> Result<serde_json::Value, &'static str> {
    let now = anew().await;
    bounded(move || report(now), PROBE_DEADLINE).await
}

/// What macOS lets this very process do, for the server that started it.
#[must_use]
pub fn here() -> String {
    probe::statuses().join(",")
}

/// The same of a program that is started now.
async fn anew() -> Option<[&'static str; 3]> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let asks = tokio::process::Command::new(phux_config::instance::running_executable().ok()?)
        .args(ASKS)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let said = tokio::time::timeout(ANEW_WITHIN, asks).await.ok()?.ok()?;
    let said = said.status.success().then_some(said.stdout)?;
    parse_statuses(std::str::from_utf8(&said).ok()?.trim())
}

/// Run `probe` on the single probe worker, giving up after `deadline`.
async fn bounded<T: Send + 'static>(
    probe: impl FnOnce() -> T + Send + 'static,
    deadline: Duration,
) -> Result<T, &'static str> {
    let Ok(permit) = PROBE_WORKER.try_acquire() else {
        return Err("an earlier privacy check is still running; retry later");
    };
    // Tokio joins its blocking pool on shutdown, even after our deadline.
    // A stuck OS call must hold only this one permit, not the server open.
    let (reply, result) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("phux-privacy".into())
        .spawn(move || {
            let value = probe();
            drop(permit);
            let _ = reply.send(value);
        })
        .map_err(|_| "the privacy check could not start")?;
    match tokio::time::timeout(deadline, result).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(_)) => Err("the privacy check failed"),
        Err(_) => Err("the privacy check did not answer in time"),
    }
}

/// The statuses this process started with; `execve` keeps the process, so
/// an upgrade hands them on (`PHUX_UPGRADE_PRIVACY_AT_START`).
static AT_START: OnceLock<[&'static str; 3]> = OnceLock::new();

/// Record [`AT_START`]: `inherited` from the image an upgrade replaced, or
/// probed now on a thread of its own (the probes can block).
pub(crate) fn remember_start(inherited: Option<&str>) {
    if let Some(statuses) = inherited.and_then(parse_statuses) {
        let _ = AT_START.set(statuses);
    } else if cfg!(target_os = "macos") {
        let _ = std::thread::Builder::new()
            .name("phux-privacy-start".into())
            .spawn(|| AT_START.get_or_init(probe::statuses));
    }
}

/// [`AT_START`] as the upgrade's environment carries it.
pub(crate) fn at_start_env() -> Option<String> {
    AT_START.get().map(|statuses| statuses.join(","))
}

fn parse_statuses(value: &str) -> Option<[&'static str; 3]> {
    let known = |status: &str| {
        ["granted", "denied", "not_determined"]
            .into_iter()
            .find(|known| *known == status)
            .unwrap_or("unknown")
    };
    let statuses: Vec<_> = value.split(',').map(known).collect();
    statuses.try_into().ok()
}

/// The answer: `{"executable", "responsible_path", "permissions": [{"service",
/// "status", "at_start"}]}`, a status one of `granted`, `denied`,
/// `not_determined`, `unknown`; `at_start` is null until recorded. Without
/// `now` this process asks.
fn report(now: Option<[&'static str; 3]>) -> serde_json::Value {
    let executable = phux_config::instance::running_executable().ok();
    let services = ["full_disk_access", "screen_recording", "accessibility"];
    let now = now.unwrap_or_else(probe::statuses);
    let at_start = AT_START.get();
    let permissions: Vec<_> = (0..services.len())
        .map(|i| {
            serde_json::json!({
                "service": services[i],
                "status": now[i],
                "at_start": at_start.map(|statuses| statuses[i]),
            })
        })
        .collect();
    serde_json::json!({
        "executable": executable,
        "responsible_path": probe::responsible_path().map(|path| enclosing_app(&path)),
        "permissions": permissions,
    })
}

/// The outermost `.app` bundle `path` sits in (what System Settings lists
/// and what to drag in), else `path` itself.
fn enclosing_app(path: &Path) -> PathBuf {
    let mut bundle = PathBuf::new();
    for component in path.components() {
        bundle.push(component);
        if Path::new(component.as_os_str())
            .extension()
            .is_some_and(|ext| ext == "app")
        {
            return bundle;
        }
    }
    path.to_path_buf()
}

#[cfg(target_os = "macos")]
mod probe {
    use std::ffi::{CStr, OsString, c_void};
    use std::os::unix::ffi::OsStringExt as _;
    use std::path::PathBuf;
    use std::time::Duration;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        safe fn CGPreflightScreenCaptureAccess() -> bool;
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        safe fn AXIsProcessTrusted() -> bool;
    }

    const fn yes_no(granted: bool) -> &'static str {
        if granted { "granted" } else { "denied" }
    }

    /// Full Disk Access, Screen Recording, Accessibility.
    pub(super) fn statuses() -> [&'static str; 3] {
        [
            full_disk_access(),
            fresh(
                yes_no(CGPreflightScreenCaptureAccess()),
                c"kTCCServiceScreenCapture",
            ),
            fresh(yes_no(AXIsProcessTrusted()), c"kTCCServiceAccessibility"),
        ]
    }

    /// `public`, unless it says no and TCC answers for `service`.
    fn fresh(public: &'static str, service: &CStr) -> &'static str {
        if public == "granted" {
            return public;
        }
        match preflight(service) {
            Some(0) => "granted",
            Some(1) => "denied",
            Some(2) => "not_determined",
            _ => public,
        }
    }

    /// `TCCAccessPreflight(service, NULL)`: 0 granted, 1 denied, 2 never
    /// asked. A private call that never prompts, so it is resolved at run time
    /// and its absence is `None`.
    fn preflight(service: &CStr) -> Option<i32> {
        type Preflight = unsafe extern "C" fn(*const c_void, *const c_void) -> i32;
        // SAFETY: loads (or re-references) a system framework and looks up
        // two symbols in it; null answers are handled.
        let (call, name) = unsafe {
            let tcc = libc::dlopen(
                c"/System/Library/PrivateFrameworks/TCC.framework/TCC".as_ptr(),
                libc::RTLD_LAZY,
            );
            if tcc.is_null() {
                return None;
            }
            (
                libc::dlsym(tcc, c"TCCAccessPreflight".as_ptr()),
                libc::dlsym(tcc, service.as_ptr()),
            )
        };
        if call.is_null() || name.is_null() {
            return None;
        }
        // SAFETY: the symbol has had this signature since macOS 10.9, and a
        // `kTCCService…` symbol is a constant CFStringRef.
        unsafe {
            let call: Preflight = std::mem::transmute(call);
            Some(call(*name.cast::<*const c_void>(), std::ptr::null()))
        }
    }

    /// An endpoint agent can hold the open indefinitely. Leave time for
    /// the other checks and never start a second open while one is stuck.
    fn full_disk_access() -> &'static str {
        static OPEN: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
        let Ok(permit) = OPEN.try_acquire() else {
            return "unknown";
        };
        let (send, result) = std::sync::mpsc::sync_channel(1);
        let worker = std::thread::Builder::new()
            .name("phux-disk-check".into())
            .spawn(move || {
                let status = disk_status();
                drop(permit);
                let _ = send.send(status);
            });
        if worker.is_err() {
            return "unknown";
        }
        result
            .recv_timeout(Duration::from_secs(1))
            .map_or("unknown", |status| {
                fresh(status, c"kTCCServiceSystemPolicyAllFiles")
            })
    }

    fn disk_status() -> &'static str {
        match std::fs::File::open("/Library/Application Support/com.apple.TCC/TCC.db") {
            Ok(_) => "granted",
            Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => "denied",
            Err(_) => "unknown",
        }
    }

    /// The program macOS charges this process's privacy requests to: itself
    /// under launchd, or the app that started it (a terminal running
    /// `phux`). The lookup is a private libsystem call, so it is resolved at
    /// run time and its absence is `None`.
    pub(super) fn responsible_path() -> Option<PathBuf> {
        type Responsible = unsafe extern "C" fn(libc::pid_t) -> libc::pid_t;
        // SAFETY: a symbol lookup in the already-loaded images; a null
        // answer is handled.
        let symbol = unsafe {
            libc::dlsym(
                libc::RTLD_DEFAULT,
                c"responsibility_get_pid_responsible_for_pid".as_ptr(),
            )
        };
        if symbol.is_null() {
            return None;
        }
        // SAFETY: the symbol has had this signature since macOS 10.14.
        let responsible: Responsible = unsafe { std::mem::transmute(symbol) };
        let own = libc::pid_t::try_from(std::process::id()).ok()?;
        // SAFETY: takes and returns a pid; no memory is shared.
        let pid = unsafe { responsible(own) };
        if pid <= 0 {
            return None;
        }
        let mut buf = vec![0_u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        let len = u32::try_from(buf.len()).ok()?;
        // SAFETY: `buf` is writable for `len` bytes.
        let written = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), len) };
        buf.truncate(usize::try_from(written).ok().filter(|&n| n > 0)?);
        Some(PathBuf::from(OsString::from_vec(buf)))
    }
}

#[cfg(not(target_os = "macos"))]
mod probe {
    pub(super) const fn statuses() -> [&'static str; 3] {
        ["unknown"; 3]
    }

    pub(super) const fn responsible_path() -> Option<std::path::PathBuf> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_names_three_services_and_a_known_status_each() {
        let report = report(None);
        let given = super::report(Some(["denied", "granted", "unknown"]));
        assert_eq!(given["permissions"][1]["status"], "granted");
        let services: Vec<&str> = report["permissions"]
            .as_array()
            .expect("an array")
            .iter()
            .map(|row| {
                let status = row["status"].as_str().expect("a status");
                assert!(
                    ["granted", "denied", "not_determined", "unknown"].contains(&status),
                    "{row}"
                );
                row["service"].as_str().expect("a service")
            })
            .collect();
        assert_eq!(
            services,
            ["full_disk_access", "screen_recording", "accessibility"]
        );
        assert!(report["executable"].is_string(), "{report}");
        assert!(report.get("responsible_path").is_some(), "{report}");
    }

    /// A probe that blocks (a held `TCC.db`, a wedged `tccd`) must cost the
    /// caller a deadline, never the event loop, and must not pile up workers.
    /// One test, since the worker permit is process-wide.
    #[test]
    fn a_stuck_probe_times_out_and_holds_the_only_worker() -> std::io::Result<()> {
        fn stuck() -> u8 {
            std::thread::sleep(Duration::from_millis(400));
            1
        }
        fn quick() -> u8 {
            2
        }
        let runtime = || {
            tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
        };
        let rt = runtime()?;
        let started = std::time::Instant::now();
        assert_eq!(
            rt.block_on(bounded(stuck, Duration::from_millis(50))),
            Err("the privacy check did not answer in time")
        );
        drop(rt);
        assert!(
            started.elapsed() < Duration::from_millis(300),
            "runtime shutdown waited on the probe"
        );
        let rt = runtime()?;
        assert_eq!(
            rt.block_on(bounded(quick, Duration::from_secs(1))),
            Err("an earlier privacy check is still running; retry later")
        );
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(rt.block_on(bounded(quick, Duration::from_secs(1))), Ok(2));
        Ok(())
    }

    #[test]
    fn the_start_statuses_survive_the_upgrade_env() {
        let carried = ["granted", "denied", "not_determined"].join(",");
        assert_eq!(
            parse_statuses(&carried),
            Some(["granted", "denied", "not_determined"])
        );
        assert_eq!(
            parse_statuses("granted,bogus,denied"),
            Some(["granted", "unknown", "denied"])
        );
        assert_eq!(parse_statuses("granted"), None);
    }

    #[test]
    fn the_responsible_path_is_the_outermost_app() {
        assert_eq!(
            enclosing_app(Path::new(
                "/Applications/Ghostty.app/Contents/MacOS/ghostty"
            )),
            Path::new("/Applications/Ghostty.app")
        );
        assert_eq!(
            enclosing_app(Path::new("/usr/local/bin/phux")),
            Path::new("/usr/local/bin/phux")
        );
    }
}
