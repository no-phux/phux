//! Rex's server and client methods.

use std::fmt::Write as _;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use phux_protocol::ids::hex16;
use serde_json::{Map, Value, json};

use crate::host::{ApiError, Args};

use super::args;
use super::conn::Ctx;

/// This program's client id: phux has no client registry a script can
/// read, so the id names this process.
pub(super) fn client_id() -> String {
    format!("client:phux-lua-{}", std::process::id())
}

/// When this process first talked to a server.
fn connected_at() -> SystemTime {
    static AT: OnceLock<SystemTime> = OnceLock::new();
    *AT.get_or_init(SystemTime::now)
}

/// `server.status`: what phux reports about the server it answers on.
pub(super) async fn status(ctx: &mut Ctx) -> Result<Value, ApiError> {
    let sessions = ctx.snapshot().await?.sessions.len();
    let socket = ctx.socket().display().to_string();
    let conn = ctx.conn().await?;
    let mut status = Map::new();
    if let Some(pid) = conn.peer_pid() {
        status.insert("pid".into(), pid.into());
    }
    if let Some(id) = conn.server_id() {
        status.insert("instance_id".into(), hex(id).into());
    }
    status.insert("session_count".into(), sessions.into());
    status.insert(
        "listeners".into(),
        json!([{
            "endpoint": format!("unix://{socket}"),
            "addresses": [socket],
            "transport": "unix",
            "admission": "peer_credentials",
            "primary": true,
        }]),
    );
    Ok(Value::Object(status))
}

fn hex(bytes: &[u8]) -> String {
    <&[u8; 16]>::try_from(bytes).map_or_else(
        |_| {
            bytes.iter().fold(String::new(), |mut text, byte| {
                let _ = write!(text, "{byte:02x}");
                text
            })
        },
        hex16,
    )
}

/// `server.version`: this phux build, which speaks the server's protocol.
pub(super) fn version() -> Value {
    json!({
        "rex_version": env!("CARGO_PKG_VERSION"),
        "platform": platform(),
        "dirty": false,
    })
}

/// The build's platform in Rex's spelling, such as `darwin_arm64`.
fn platform() -> String {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        other => other,
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "amd64",
        other => other,
    };
    format!("{os}_{arch}")
}

/// `client.list`: phux keeps no client list a script can read, so the
/// list holds only this process.
pub(super) fn list(args: &Args) -> Result<Value, ApiError> {
    if args::optional(args, "session_id")?.is_some() {
        return Ok(json!({ "clients": [] }));
    }
    Ok(json!({ "clients": [{
        "client_id": client_id(),
        "info": {"kind": "cli", "name": "phux-lua", "version": env!("CARGO_PKG_VERSION")},
        "principal": {
            "kind": "peer",
            "transport": "unix",
            "display": format!("pid {}", std::process::id()),
            "pid": std::process::id(),
        },
        "connected_at": rfc3339(connected_at()),
        "connection_state": "connected",
    }]}))
}

/// `client.set_label`: accepted; phux has nowhere to show it.
pub(super) fn set_label(args: &Args) -> Result<Value, ApiError> {
    args::text(args, "label")?;
    Ok(json!({}))
}

/// `time` as an RFC 3339 UTC timestamp, to the second.
pub(super) fn rfc3339(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rest = secs % 86_400;
    let (year, month, day) = civil(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// The calendar date `days` after 1970-01-01 (Howard Hinnant's algorithm).
const fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn timestamps_are_rfc3339_utc() {
        assert_eq!(rfc3339(UNIX_EPOCH), "1970-01-01T00:00:00Z");
        let leap = UNIX_EPOCH + Duration::from_secs(951_782_400 + 3661);
        assert_eq!(rfc3339(leap), "2000-02-29T01:01:01Z");
        let late = UNIX_EPOCH + Duration::from_secs(1_798_761_599);
        assert_eq!(rfc3339(late), "2026-12-31T23:59:59Z");
    }

    #[test]
    fn the_client_list_holds_this_process() {
        let listed = list(&Args::new()).unwrap();
        assert_eq!(listed["clients"][0]["client_id"], client_id());
        let mut scoped = Args::new();
        scoped.insert("session_id".into(), "session:x".into());
        assert_eq!(list(&scoped).unwrap(), json!({"clients": []}));
    }
}
