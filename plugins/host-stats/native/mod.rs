//! Native worker for the host-stats plugin. `--run` is the plugin's startup
//! sidecar: it samples this host every minute, appends the sample to a
//! week-long ring in the plugin's state directory, and publishes the
//! latest sample plus a downsampled day as `phux.host-stats/v1`.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Stdio};
use std::time::Duration;

use phux_client::attach::AttachError;
use phux_client::attach::connection::Connection;
use phux_client::global_metadata::{self, WriteError};
use phux_config::socket::default_socket_path;
use serde::{Deserialize, Serialize};

use crate::commands::json_err::{self, CliError, codes};
use crate::commands::server_target::ServerTarget;

/// The Global key the document is published under.
const STATS_KEY: &str = "phux.host-stats/v1";
const PLUGIN_ID: &str = "com.phux.host-stats";
/// Time between samples.
const INTERVAL: Duration = Duration::from_secs(60);
/// Samples kept: seven days at one a minute.
const RING_MAX: usize = 7 * 24 * 60;
/// The published series cover this long, ending at the latest sample.
const SERIES_WINDOW_MS: i64 = 24 * 60 * 60 * 1000;
/// Points per published series.
const SERIES_POINTS: usize = 120;
/// The interval each point covers.
const SERIES_STEP_MS: i64 = SERIES_WINDOW_MS / 120;
/// Processes listed in `top`.
const TOP_PROCESSES: usize = 3;
/// Longer process names are cut to this many characters.
const MAX_NAME_CHARS: usize = 48;

/// One measurement of this host. A field the platform could not read is
/// `None` and left out of the JSON.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Sample {
    /// When it was taken (Unix ms).
    t: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    load: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cores: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mem_free_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    swap_used_mb: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    disk_free_gb: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    agents: Option<u32>,
    /// Only the latest sample carries it; the ring drops it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    top: Vec<Process>,
}

/// A process by resident memory.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Process {
    name: String,
    mb: u64,
}

/// The ring of past samples, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct History {
    #[serde(default)]
    samples: VecDeque<Sample>,
}

impl History {
    /// Append `sample` without its process list, dropping the oldest past
    /// [`RING_MAX`].
    fn push(&mut self, mut sample: Sample) {
        sample.top.clear();
        self.samples.push_back(sample);
        while self.samples.len() > RING_MAX {
            self.samples.pop_front();
        }
    }

    fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Replace the state file atomically.
    fn save(&self, path: &Path) -> std::io::Result<()> {
        let tmp = path.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec(self).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(&tmp, path)
    }

    /// One metric over the day ending at `now_ms`, in [`SERIES_POINTS`]
    /// equal buckets. Each bucket keeps its largest value (`max`) or its
    /// smallest, so a spike or a dip survives; an empty bucket is `None`.
    fn series(
        &self,
        now_ms: i64,
        metric: fn(&Sample) -> Option<f64>,
        max: bool,
    ) -> Vec<Option<f64>> {
        let start = now_ms - SERIES_WINDOW_MS;
        let mut points = vec![None; SERIES_POINTS];
        for sample in &self.samples {
            let Some(value) = metric(sample).filter(|_| sample.t > start && sample.t <= now_ms)
            else {
                continue;
            };
            let bucket = usize::try_from((sample.t - start) / SERIES_STEP_MS)
                .unwrap_or(0)
                .min(SERIES_POINTS - 1);
            let slot: &mut Option<f64> = &mut points[bucket];
            *slot = Some(match *slot {
                Some(kept) if max => kept.max(value),
                Some(kept) => kept.min(value),
                None => value,
            });
        }
        points
    }
}

/// The published document: `latest` and the day of history in `history`.
fn document(host: &str, latest: &Sample, history: &History) -> Vec<u8> {
    let now = latest.t;
    let series = |metric: fn(&Sample) -> Option<f64>, max: bool| history.series(now, metric, max);
    #[expect(
        clippy::cast_precision_loss,
        reason = "MB and agent counts fit an f64 exactly"
    )]
    let value = serde_json::json!({
        "v": 1,
        "host": host,
        "latest": latest,
        "series": {
            "start_ms": now - SERIES_WINDOW_MS,
            "step_s": SERIES_STEP_MS / 1000,
            "load1": series(|s| s.load.map(|l| l[0]), true),
            "mem_free_pct": series(|s| s.mem_free_pct, false),
            "swap_used_mb": series(|s| s.swap_used_mb.map(|mb| mb as f64), true),
            "disk_free_gb": series(|s| s.disk_free_gb, false),
            "agents": series(|s| s.agents.map(f64::from), true),
        },
    });
    serde_json::to_vec(&value).unwrap_or_default()
}

/// Round to `places` decimals, so the ring and document stay small.
fn round(value: f64, places: i32) -> f64 {
    let scale = 10f64.powi(places);
    (value * scale).round() / scale
}

/// The three load averages from `/proc/loadavg` (`0.52 0.58 0.59 1/389 123`)
/// or macOS `vm.loadavg` (`{ 1.04 1.51 1.68 }`).
fn parse_loadavg(text: &str) -> Option<[f64; 3]> {
    let mut fields = text
        .split_whitespace()
        .filter(|field| *field != "{" && *field != "}")
        .map(|field| field.parse::<f64>().ok().map(|v| round(v, 2)));
    Some([fields.next()??, fields.next()??, fields.next()??])
}

/// Megabytes from a `vm.swapusage` size: `5015.94M`, `1.50G`, `512.00K`.
fn parse_size_mb(text: &str) -> Option<f64> {
    let (number, unit) = text.split_at(text.len().checked_sub(1)?);
    let number: f64 = number.parse().ok()?;
    Some(match unit {
        "K" => number / 1024.0,
        "M" => number,
        "G" => number * 1024.0,
        "T" => number * 1024.0 * 1024.0,
        _ => return None,
    })
}

/// Used swap from macOS `vm.swapusage`:
/// `total = 6144.00M  used = 5015.94M  free = 1128.06M  (encrypted)`.
fn parse_swapusage(text: &str) -> Option<u64> {
    let used = text.split("used =").nth(1)?.split_whitespace().next()?;
    whole_mb(parse_size_mb(used)?)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a rounded, non-negative size in MB"
)]
fn whole_mb(mb: f64) -> Option<u64> {
    (mb.is_finite() && mb >= 0.0).then(|| mb.round() as u64)
}

/// Fold the output of `sysctl vm.loadavg hw.ncpu vm.swapusage
/// kern.memorystatus_level` into `sample`. `kern.memorystatus_level` is the
/// figure `memory_pressure` prints as "System-wide memory free percentage".
fn parse_sysctl(text: &str, sample: &mut Sample) {
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "vm.loadavg" => sample.load = parse_loadavg(value),
            "hw.ncpu" => sample.cores = value.parse().ok(),
            "vm.swapusage" => sample.swap_used_mb = parse_swapusage(value),
            "kern.memorystatus_level" => sample.mem_free_pct = value.parse().ok(),
            _ => {}
        }
    }
}

/// Fold Linux `/proc/meminfo` into `sample`: free memory is `MemAvailable`
/// over `MemTotal`, used swap `SwapTotal` minus `SwapFree`.
fn parse_meminfo(text: &str, sample: &mut Sample) {
    let kb = |name: &str| -> Option<u64> {
        text.lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    };
    if let (Some(total), Some(available)) = (kb("MemTotal"), kb("MemAvailable"))
        && total > 0
    {
        #[expect(clippy::cast_precision_loss, reason = "a percentage")]
        let pct = available as f64 * 100.0 / total as f64;
        sample.mem_free_pct = Some(round(pct, 1));
    }
    if let (Some(total), Some(free)) = (kb("SwapTotal"), kb("SwapFree")) {
        sample.swap_used_mb = Some(total.saturating_sub(free) / 1024);
    }
}

/// The [`TOP_PROCESSES`] largest processes from `ps -Ao rss=,comm=`
/// (resident KiB, then the command, a full path on macOS).
fn parse_ps(text: &str) -> Vec<Process> {
    let mut processes: Vec<Process> = text
        .lines()
        .filter_map(|line| {
            let (rss, command) = line.trim_start().split_once(char::is_whitespace)?;
            let kib: u64 = rss.parse().ok()?;
            let command = command.trim();
            let name = command.rsplit('/').next().unwrap_or(command);
            (!name.is_empty()).then(|| Process {
                name: name.chars().take(MAX_NAME_CHARS).collect(),
                mb: kib / 1024,
            })
        })
        .collect();
    processes.sort_by_key(|p| std::cmp::Reverse(p.mb));
    processes.truncate(TOP_PROCESSES);
    processes
}

/// Free space for unprivileged users on the volume holding `path`, in GB.
fn disk_free_gb(path: &str) -> Option<f64> {
    let stat = rustix::fs::statvfs(path).ok()?;
    #[expect(clippy::cast_precision_loss, reason = "GB to one decimal")]
    let gb = stat.f_bavail.saturating_mul(stat.f_frsize) as f64 / 1e9;
    Some(round(gb, 1))
}

/// A command's stdout, or empty when it cannot run.
fn output(program: &str, args: &[&str]) -> String {
    std::process::Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_or_default(|out| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Measure this host now: one `sysctl` and one `ps` on macOS, `/proc` reads
/// and one `ps` on Linux. `agents` is filled in by the caller.
fn sample_host(now_ms: i64) -> Sample {
    let mut sample = Sample {
        t: now_ms,
        ..Sample::default()
    };
    if cfg!(target_os = "macos") {
        let sysctl = output(
            "/usr/sbin/sysctl",
            &[
                "vm.loadavg",
                "hw.ncpu",
                "vm.swapusage",
                "kern.memorystatus_level",
            ],
        );
        parse_sysctl(&sysctl, &mut sample);
        sample.disk_free_gb = disk_free_gb("/System/Volumes/Data").or_else(|| disk_free_gb("/"));
    } else {
        let read = |path| std::fs::read_to_string(path).unwrap_or_default();
        sample.load = parse_loadavg(&read("/proc/loadavg"));
        sample.cores = std::thread::available_parallelism()
            .ok()
            .and_then(|n| u32::try_from(n.get()).ok());
        parse_meminfo(&read("/proc/meminfo"), &mut sample);
        sample.disk_free_gb = disk_free_gb("/");
    }
    sample.top = parse_ps(&output("ps", &["-Ao", "rss=,comm="]));
    sample
}

/// Panes on this server (not a satellite's) that carry an agent record.
async fn count_agents(conn: &mut Connection) -> Result<u32, AttachError> {
    let (snapshot, _) = phux_client::state::get_state_on(conn).await?.into_parts();
    let panes: Vec<_> = phux_client::resource::terminals(&snapshot)
        .filter(|pane| pane.id.is_local())
        .map(|pane| &pane.id)
        .collect();
    let (answers, _) = phux_client::agent_record::get_records(conn, &panes, 0x10).await?;
    let agents = answers
        .into_iter()
        .filter(|answer| matches!(answer, Ok(Some(_))))
        .count();
    Ok(u32::try_from(agents).unwrap_or(u32::MAX))
}

/// `--run` samples and publishes every [`INTERVAL`] until the server stops
/// it; a failed publish exits 1 so the server restarts it with backoff (each
/// sample is saved first). Without it, prints a fresh sample against the
/// saved history: a summary, or with `--json` the document.
pub(crate) fn run(run: bool, json: bool, socket: Option<PathBuf>) -> ExitCode {
    let socket = socket.unwrap_or_else(default_socket_path);
    // A sidecar's `PHUX_PLUGIN_STATE` is private to the sidecar; the root is
    // the plugin's own directory, the one the show action is handed.
    let dir = std::env::var_os("PHUX_PLUGIN_STATE_ROOT")
        .or_else(|| std::env::var_os("PHUX_PLUGIN_STATE"))
        .filter(|_| std::env::var("PHUX_PLUGIN_ID").as_deref() == Ok(PLUGIN_ID))
        .map_or_else(
            || phux_plugin::paths::default_plugin_state_dir(PLUGIN_ID),
            PathBuf::from,
        );
    let name: String = socket
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let path = dir.join(format!("{name}.json"));
    let host = phux_config::instance::local_host_name();
    let rt = match crate::commands::cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return code,
    };
    let target = ServerTarget::local(&socket);
    let mut history = History::load(&path);
    if !run {
        let mut latest = sample_host(crate::commands::unix_time_ms());
        latest.agents = rt
            .block_on(async { count_agents(&mut target.connect().await?).await })
            .ok();
        history.push(latest.clone());
        if json {
            outln!(
                "{}",
                String::from_utf8_lossy(&document(&host, &latest, &history))
            );
        } else {
            print_summary(&host, &latest, history.samples.len());
        }
        return ExitCode::SUCCESS;
    }
    if let Err(err) = phux_plugin::paths::create_state_dir(&dir) {
        let err = CliError::new(
            codes::TRANSPORT,
            format!("cannot open host stats at {}: {err}", dir.display()),
            "check the directory is writable",
        );
        return json_err::emit(false, &err, 1);
    }
    loop {
        let mut latest = sample_host(crate::commands::unix_time_ms());
        let written = rt.block_on(async {
            let mut conn = target.connect().await;
            if let Ok(conn) = &mut conn {
                latest.agents = count_agents(conn).await.ok();
            }
            history.push(latest.clone());
            if let Err(err) = history.save(&path) {
                warn!("host stats: could not save {}: {err}", path.display());
            }
            let bytes = document(&host, &latest, &history);
            global_metadata::write(&mut conn?, STATS_KEY, bytes).await
        });
        match written {
            Ok(()) => {}
            Err(WriteError::Refused(refusal)) => {
                let err = CliError::new(
                    codes::TRANSPORT,
                    format!("the server refused {STATS_KEY}: {refusal}"),
                    "check this connection's grant covers `bind@global`",
                );
                return json_err::emit(false, &err, 1);
            }
            Err(WriteError::Attach(err)) => {
                return target.report_unreachable(false, &err, "host stats");
            }
        }
        std::thread::sleep(INTERVAL);
    }
}

fn print_summary(host: &str, latest: &Sample, samples: usize) {
    let or_dash = |value: Option<String>| value.unwrap_or_else(|| "-".to_owned());
    outln!("host     {host}");
    outln!(
        "load     {} ({} cores)",
        or_dash(latest.load.map(|[a, b, c]| format!("{a} {b} {c}"))),
        or_dash(latest.cores.map(|n| n.to_string()))
    );
    outln!(
        "memory   {}% free",
        or_dash(latest.mem_free_pct.map(|v| v.to_string()))
    );
    outln!(
        "swap     {} MB used",
        or_dash(latest.swap_used_mb.map(|v| v.to_string()))
    );
    outln!(
        "disk     {} GB free",
        or_dash(latest.disk_free_gb.map(|v| v.to_string()))
    );
    outln!("agents   {}", or_dash(latest.agents.map(|v| v.to_string())));
    let top: Vec<String> = latest
        .top
        .iter()
        .map(|p| format!("{} {} MB", p.name, p.mb))
        .collect();
    outln!("top      {}", top.join(", "));
    outln!("history  {samples} samples");
}

#[cfg(test)]
mod test_host_stats;
