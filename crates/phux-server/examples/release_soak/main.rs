//! `release_soak`: the long-running multi-client release soak (bead
//! phux-slogic.5.8). Local only, never in CI.
//!
//! Starts its own throwaway server in a child process (temp state dir and
//! socket, scrubbed environment), seeds one pane with a warm 50k-line
//! history, a full-screen TUI and a sequence-numbered producer, then runs N
//! wire clients over UDS, QUIC, `wss://` (TLS and a bearer, the certificate
//! pinned) and a route through an in-process QUIC relay. One client
//! deliberately stalls its history cache. Every client checks raw output for
//! gaps, duplicates and reordering (wire `seq` and line content), pages the
//! whole history, reconnects on a schedule and at every bootstrap milestone,
//! and must converge within a bound. Server and client RSS are sampled and
//! bounded. Any violation fails the run at once; nothing is retried.
//!
//!   `just soak-long 24h`
//!   `cargo run --release -p phux-server --example release_soak -- --duration 60s`
//!
//! Cross-host: `release_soak serve --dir DIR --quic 0.0.0.0:7444` on the
//! server host prints a JSON announce line; pass its address, token and pin
//! to `release_soak --connect quic://HOST:7444 --token HEX --pin SHA256`.
//!
//! Artifacts land in `~/phux-release-soak/<stamp>/`: `config.json`,
//! `metrics.jsonl`, `checkpoint.json`, and `success.json` or `failure.json`
//! (the first failure, never overwritten). See `docs/development.md#release-soak`.
//!
//! `--with-rune BIN` (and `--with-rune-phone`) and `--with-browser` add
//! rendering clients: a headless Phux Rune window and headless Chrome
//! running the web client, judged by what they show (`participant.rs`).
//! The browser attaches over WebTransport, the only client that speaks it.
//!
//! `--loopback-posture` runs the server as `phux server` runs on localhost:
//! no bearer on any listener, and plaintext `ws://` in place of `wss://`
//! (the browser then attaches over `ws://`).

#![allow(
    clippy::print_stdout,
    clippy::print_stderr,
    clippy::expect_used,
    reason = "operator-facing harness reports to the terminal and its artifacts"
)]

mod client;
mod cut;
mod fleet;
mod link;
mod participant;
mod serve;
mod stream;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Everything a client-side run needs.
#[derive(Debug, Clone)]
pub(crate) struct RunConfig {
    pub(crate) duration: Duration,
    pub(crate) clients: usize,
    /// Producer lines per second (local mode; a `serve` host sets its own).
    pub(crate) rate: u32,
    pub(crate) stall: Duration,
    pub(crate) reconnect_every: Duration,
    pub(crate) sample_every: Duration,
    pub(crate) artifacts: PathBuf,
    /// `None` starts a local server; `Some` dials an external `serve`.
    pub(crate) connect: Option<Remote>,
    pub(crate) limits: Limits,
    /// A `phux-rune` binary to run headless beside the fleet.
    pub(crate) rune: Option<PathBuf>,
    /// A second Rune window in the phone form.
    pub(crate) rune_phone: bool,
    /// Headless Chrome running the web client.
    pub(crate) browser: bool,
    /// The local server's WebSocket is plaintext loopback `ws://`.
    pub(crate) loopback: bool,
}

/// An external `release_soak serve` reached over QUIC.
#[derive(Debug, Clone)]
pub(crate) struct Remote {
    pub(crate) addr: SocketAddr,
    pub(crate) token: String,
    pub(crate) pin: Option<String>,
}

/// Failure bounds. See `docs/development.md#release-soak` for the reasoning.
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub(crate) struct Limits {
    /// BEGIN (or a tombstone, or a stall ending) to caught-up live output.
    pub(crate) resync_ms: u128,
    /// A live client must reach the fleet's front of this long ago.
    pub(crate) convergence_ms: u128,
    /// A live client must see new output at least this often.
    pub(crate) idle_ms: u128,
    /// One `HISTORY_REQUEST` to its page.
    pub(crate) history_page_ms: u128,
    pub(crate) server_rss_mib: u64,
    pub(crate) client_rss_mib: u64,
    /// A rendering participant's RSS (Rune) or page memory (browser).
    pub(crate) participant_rss_mib: u64,
    /// Allowed post-warm-up growth of the trailing RSS median: the larger of
    /// this percentage of the baseline and `rss_growth_floor_mib`.
    pub(crate) rss_growth_pct: u64,
    pub(crate) rss_growth_floor_mib: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            resync_ms: 15_000,
            convergence_ms: 10_000,
            idle_ms: 10_000,
            history_page_ms: 10_000,
            server_rss_mib: 768,
            client_rss_mib: 512,
            participant_rss_mib: 1024,
            rss_growth_pct: 50,
            rss_growth_floor_mib: 64,
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("serve") {
        return match serve::parse(&args[1..]) {
            Ok(cfg) => serve::main(&cfg),
            Err(error) => usage_error(&error),
        };
    }
    match parse(&args) {
        Ok(cfg) => fleet::main(&cfg),
        Err(error) => usage_error(&error),
    }
}

fn usage_error(error: &str) -> ExitCode {
    eprintln!("release-soak: {error}\n\n{USAGE}");
    ExitCode::from(2)
}

const USAGE: &str = "\
usage: release_soak [--duration 24h] [--clients 8] [--rate 200] [--stall D]
                    [--reconnect-every D] [--sample-every 10s] [--artifacts DIR]
                    [--resync-limit 15s] [--rss-growth-pct 50]
                    [--connect quic://HOST:PORT --token HEX [--pin SHA256]]
                    [--with-rune BIN [--with-rune-phone]] [--with-browser] [--loopback-posture]
       release_soak serve --dir DIR [--quic ADDR] [--ws ADDR] [--wt ADDR] [--relay ADDR]
                          [--loopback-posture] [--rate 200]
durations: 1500ms, 60s, 90m, 24h, or bare seconds";

/// Native history cuts one pane holds at once (`MAX_NATIVE_HISTORY_CLIENTS`).
const NATIVE_VIEWERS: usize = 8;

fn parse(args: &[String]) -> Result<RunConfig, String> {
    let mut duration = Duration::from_hours(24);
    let mut clients = None;
    let mut rate = 200_u32;
    let (mut stall, mut reconnect_every, mut artifacts) = (None, None, None);
    let mut sample_every = Duration::from_secs(10);
    let (mut connect, mut token, mut pin) = (None, None, None);
    let mut limits = Limits::default();
    let (mut rune, mut rune_phone, mut browser, mut loopback) = (None, false, false, false);
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let switch = match flag.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            "--with-rune-phone" => Some(&mut rune_phone),
            "--with-browser" => Some(&mut browser),
            "--loopback-posture" => Some(&mut loopback),
            _ => None,
        };
        if let Some(on) = switch {
            *on = true;
            continue;
        }
        let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--duration" => duration = parse_duration(value)?,
            "--clients" => clients = Some(parse_num(flag, value)?),
            "--rate" => rate = parse_num(flag, value)?,
            "--stall" => stall = Some(parse_duration(value)?),
            "--reconnect-every" => reconnect_every = Some(parse_duration(value)?),
            "--sample-every" => sample_every = parse_duration(value)?,
            "--artifacts" => artifacts = Some(PathBuf::from(value)),
            "--resync-limit" => limits.resync_ms = parse_duration(value)?.as_millis(),
            "--rss-growth-pct" => limits.rss_growth_pct = parse_num(flag, value)?,
            "--connect" => connect = Some(value.clone()),
            "--token" => token = Some(value.clone()),
            "--pin" => pin = Some(value.clone()),
            "--with-rune" => {
                let bin = std::fs::canonicalize(value)
                    .map_err(|e| format!("--with-rune {value}: {e}"))?;
                rune = Some(bin);
            }
            other => return Err(format!("unknown flag {other:?}")),
        }
    }
    let clients = wire_clients(
        clients,
        rune.as_deref(),
        rune_phone,
        rune.is_some() || browser || loopback,
        connect.is_some(),
    )?;
    if rate == 0 || sample_every.is_zero() || duration.is_zero() {
        return Err("--rate, --sample-every and --duration must be positive".to_owned());
    }
    let connect = connect
        .map(|target| {
            let addr = target
                .strip_prefix("quic://")
                .ok_or("--connect takes quic://HOST:PORT")?
                .parse::<SocketAddr>()
                .map_err(|e| format!("--connect address: {e}"))?;
            // A token minted by `serve` into its own temp store is the proof
            // that the far end is a throwaway soak server: a production
            // server's store never holds it, so it refuses the dial.
            let token = token
                .clone()
                .ok_or("--connect needs the --token `serve` printed")?;
            Ok::<_, String>(Remote {
                addr,
                token,
                pin: pin.clone(),
            })
        })
        .transpose()?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    Ok(RunConfig {
        duration,
        clients,
        rate,
        stall: stall.unwrap_or_else(|| (duration / 48).clamp(secs(10), secs(300))),
        reconnect_every: reconnect_every
            .unwrap_or_else(|| (duration / 96).clamp(secs(10), secs(900))),
        sample_every,
        // Not under target/: `cargo clean` or a build-cache GC (target/ can be
        // a symlink into one) deletes it mid-run, success.json included.
        artifacts: artifacts.unwrap_or_else(|| {
            std::env::home_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join("phux-release-soak")
                .join(format!("{stamp}-{}", std::process::id()))
        }),
        connect,
        limits,
        rune,
        rune_phone,
        browser,
        loopback,
    })
}

/// How many wire clients run beside the rendering ones. A pane keeps at
/// most eight native history cuts and a viewer past that waits for a slot,
/// so rendering clients join on top of the eight wire clients and overfill
/// the pane, as a phone, a desktop, a browser and agents on one pane do.
fn wire_clients(
    clients: Option<usize>,
    rune: Option<&Path>,
    rune_phone: bool,
    needs_local: bool,
    remote: bool,
) -> Result<usize, String> {
    if rune_phone && rune.is_none() {
        return Err("--with-rune-phone needs --with-rune BIN".to_owned());
    }
    if remote && needs_local {
        return Err(
            "--with-rune, --with-browser and --loopback-posture need the local server".to_owned(),
        );
    }
    let clients = clients.unwrap_or(NATIVE_VIEWERS);
    if clients < 2 {
        return Err("--clients must be at least 2 (one active, one stalled)".to_owned());
    }
    Ok(clients)
}

const fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn parse_num<T: std::str::FromStr>(flag: &str, value: &str) -> Result<T, String> {
    value
        .parse()
        .map_err(|_| format!("{flag} wants a number, got {value:?}"))
}

/// `1500ms`, `60s`, `90m`, `24h`, or bare seconds.
pub(crate) fn parse_duration(text: &str) -> Result<Duration, String> {
    let bad = || format!("bad duration {text:?} (try 60s, 90m, 24h)");
    let (digits, unit) = text
        .find(|c: char| !c.is_ascii_digit())
        .map_or((text, ""), |at| text.split_at(at));
    let n: u64 = digits.parse().map_err(|_| bad())?;
    Ok(match unit {
        "ms" => Duration::from_millis(n),
        "" | "s" => Duration::from_secs(n),
        "m" => Duration::from_secs(n * 60),
        "h" => Duration::from_secs(n * 3600),
        _ => return Err(bad()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_parse() {
        assert_eq!(parse_duration("24h"), Ok(Duration::from_hours(24)));
        assert_eq!(parse_duration("90m"), Ok(Duration::from_secs(5400)));
        assert_eq!(parse_duration("60"), Ok(Duration::from_secs(60)));
        assert_eq!(parse_duration("1500ms"), Ok(Duration::from_millis(1500)));
        assert!(parse_duration("1d").is_err());
    }
}
