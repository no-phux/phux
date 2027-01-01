//! Opt-in interactive tracing. The terminal owns stderr.

use std::ffi::OsString;
use std::path::PathBuf;

use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;

use super::{ENV_LOG_PATH, LogFormat, appender, default_client_log_path, fmt_layer};

const DEFAULT_FILTER: &str = "phux=info,quictun=info,warn";

fn client_trace(path: Option<OsString>, filter: Option<&str>) -> Option<(PathBuf, EnvFilter)> {
    let filter = filter.map(str::trim).filter(|v| !v.is_empty());
    if let Some(path) = path.filter(|v| !v.is_empty()) {
        let level = filter
            .and_then(|v| EnvFilter::try_new(v).ok())
            .unwrap_or_else(|| EnvFilter::new(DEFAULT_FILTER));
        return Some((path.into(), level));
    }
    let filter = filter.filter(|v| !v.eq_ignore_ascii_case("off"))?;
    let level = EnvFilter::try_new(filter).ok()?;
    Some((default_client_log_path(), level))
}

/// Install opt-in tracing for a client/TUI process, before raw mode.
///
/// `PHUX_LOG` names a file. A nonempty `RUST_LOG` filter alone selects
/// [`default_client_log_path`]. A normal attach creates no trace file.
///
/// # Errors
///
/// A subscriber is already installed, or the log file cannot be opened.
pub fn init_client() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let Some((path, filter)) = client_trace(
        std::env::var_os(ENV_LOG_PATH),
        std::env::var("RUST_LOG").ok().as_deref(),
    ) else {
        return Ok(());
    };
    // Synchronous writer: `std::process::exit` skips guard flushes.
    let file_layer = fmt_layer(LogFormat::from_env(), appender(&path)?, false);
    tracing_subscriber::registry()
        .with(filter)
        .with(file_layer)
        .try_init()?;
    Ok(())
}

#[test]
fn client_trace_needs_an_explicit_path_or_filter() {
    let _lock = crate::test_support::env_lock();
    for filter in [None, Some(""), Some("  "), Some("OFF")] {
        assert!(client_trace(None, filter).is_none());
        assert!(client_trace(Some("".into()), filter).is_none());
    }
    assert_eq!(
        client_trace(None, Some("phux=debug")).map(|trace| trace.0),
        Some(default_client_log_path())
    );
    assert_eq!(
        client_trace(Some("trace.log".into()), Some("debug")).map(|trace| trace.0),
        Some(PathBuf::from("trace.log"))
    );
}
