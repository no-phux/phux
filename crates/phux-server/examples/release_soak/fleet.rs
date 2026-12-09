//! The run: start (or reach) the server, launch the clients, and monitor
//! them, the server process and memory until the deadline or the first
//! failure. Writes every artifact.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::Notify;
use tokio::time::Instant;

use crate::client::{self, Plan};
use crate::cut::MILESTONES;
use crate::link::{self, Transport};
use crate::participant::{self, Participant};
use crate::serve::{ServerChild, rss_kib};
use crate::{Limits, RunConfig};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub(crate) enum State {
    #[default]
    Connecting,
    Bootstrapping,
    Live,
    Stalled,
    Detaching,
}

/// What one client has done; serialized into every checkpoint.
#[derive(Debug, Clone, Default, Serialize)]
pub(crate) struct ClientStatus {
    pub(crate) transport: &'static str,
    pub(crate) stalled_role: bool,
    pub(crate) state: State,
    pub(crate) caught_up: bool,
    pub(crate) content_seq: u64,
    #[serde(skip)]
    pub(crate) last_progress: Option<Instant>,
    pub(crate) connects: u64,
    pub(crate) milestone_cuts: u64,
    pub(crate) graceful_detaches: u64,
    pub(crate) generations: u64,
    pub(crate) tombstones: u64,
    pub(crate) stall_cycles: u64,
    pub(crate) history_walks: u64,
    pub(crate) history_pages: u64,
    pub(crate) history_tombstones: u64,
    /// Accepted history tombstones by reason (`EXPIRED`, `STALE`, ...).
    pub(crate) history_tombstone_reasons: Vec<(String, u64)>,
    pub(crate) history_rejects: u64,
    pub(crate) history_rows_min: u64,
    pub(crate) history_rows_max: u64,
    pub(crate) max_ready_ms: u128,
    pub(crate) max_catch_up_ms: u128,
    pub(crate) max_page_ms: u128,
    pub(crate) output_frames: u64,
    pub(crate) output_bytes: u64,
    /// Type bytes of frames outside the terminal stream, counted.
    pub(crate) other_frames: Vec<(u8, u64)>,
}

impl ClientStatus {
    pub(crate) fn note_other(&mut self, type_byte: u8) {
        match self.other_frames.iter_mut().find(|(t, _)| *t == type_byte) {
            Some((_, n)) => *n += 1,
            None => self.other_frames.push((type_byte, 1)),
        }
    }
}

/// State shared by the clients and the monitor (one thread, `LocalSet`).
#[derive(Debug)]
pub(crate) struct Fleet {
    clients: RefCell<Vec<ClientStatus>>,
    failure: RefCell<Option<String>>,
    milestones: RefCell<[u64; MILESTONES.len()]>,
    front: Cell<u64>,
    history_rows: Cell<Option<u64>>,
    wake: Notify,
}

impl Fleet {
    pub(crate) fn update(&self, i: usize, edit: impl FnOnce(&mut ClientStatus)) {
        edit(&mut self.clients.borrow_mut()[i]);
    }

    /// The newest content token any client has seen.
    pub(crate) const fn front(&self) -> u64 {
        self.front.get()
    }

    pub(crate) fn saw(&self, i: usize, token: u64) {
        self.front.set(self.front.get().max(token));
        self.update(i, |s| {
            s.content_seq = token;
            s.last_progress = Some(Instant::now());
        });
    }

    pub(crate) fn milestone_cut(&self, i: usize, milestone: usize) {
        self.milestones.borrow_mut()[milestone] += 1;
        self.update(i, |s| s.milestone_cuts += 1);
    }

    /// The retained history is immutable once the pane is full-screen, so
    /// every complete walk, on any client and transport, returns the same
    /// non-zero row count as the first.
    pub(crate) fn walk_rows(&self, total: u64) -> Result<(), String> {
        let first = *self.history_rows.get().get_or_insert(total);
        self.history_rows.set(Some(first));
        if total == 0 || total != first {
            return Err(format!(
                "history walk reached FINISH with {total} rows; the first walk had {first}"
            ));
        }
        Ok(())
    }

    /// Record the first failure only, and wake the monitor.
    pub(crate) fn fail(&self, message: String) {
        self.failure.borrow_mut().get_or_insert(message);
        self.wake.notify_one();
    }

    fn snapshot(&self) -> Value {
        let milestones: serde_json::Map<String, Value> = MILESTONES
            .iter()
            .zip(*self.milestones.borrow())
            .map(|(name, n)| ((*name).to_owned(), n.into()))
            .collect();
        json!({
            "front_seq": self.front(),
            "history_rows": self.history_rows.get(),
            "milestone_cuts": milestones,
            "clients": *self.clients.borrow(),
        })
    }
}

/// Trailing-median RSS bound after warm-up; see `Limits`.
#[derive(Debug, Default, Serialize)]
pub(crate) struct RssTrack {
    baseline_kib: Option<u64>,
    max_kib: u64,
    last_kib: u64,
    #[serde(skip)]
    warm: Vec<u64>,
    #[serde(skip)]
    recent: VecDeque<u64>,
}

/// Samples per median window.
const WINDOW: usize = 6;

impl RssTrack {
    pub(crate) fn push(
        &mut self,
        who: &str,
        kib: u64,
        warmed: bool,
        cap_mib: u64,
        l: &Limits,
    ) -> Result<(), String> {
        self.max_kib = self.max_kib.max(kib);
        self.last_kib = kib;
        if kib > cap_mib * 1024 {
            return Err(format!("{who} RSS {kib} KiB exceeds the {cap_mib} MiB cap"));
        }
        if !warmed {
            return Ok(());
        }
        let Some(base) = self.baseline_kib else {
            self.warm.push(kib);
            if self.warm.len() == WINDOW {
                self.baseline_kib = Some(median(&self.warm));
            }
            return Ok(());
        };
        self.recent.push_back(kib);
        if self.recent.len() > WINDOW {
            self.recent.pop_front();
        }
        let allowed = base + (base * l.rss_growth_pct / 100).max(l.rss_growth_floor_mib * 1024);
        let now = median(&self.recent.iter().copied().collect::<Vec<_>>());
        if self.recent.len() == WINDOW && now > allowed {
            return Err(format!(
                "{who} RSS trending up: trailing median {now} KiB over the {allowed} KiB bound \
                 (post-warm-up baseline {base} KiB)"
            ));
        }
        Ok(())
    }
}

fn median(values: &[u64]) -> u64 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    sorted[sorted.len() / 2]
}

struct Artifacts {
    dir: PathBuf,
    metrics: File,
}

impl Artifacts {
    fn write(&self, name: &str, value: &Value) -> Result<(), String> {
        let tmp = self.dir.join(format!(".{name}.tmp"));
        let body = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
        fs::write(&tmp, body).map_err(|e| e.to_string())?;
        fs::rename(&tmp, self.dir.join(name)).map_err(|e| e.to_string())
    }

    fn metric(&mut self, value: &Value) -> Result<(), String> {
        writeln!(self.metrics, "{value}").map_err(|e| e.to_string())
    }
}

/// Keep only the first failure: `failure.json` is created, never replaced.
fn first_failure(dir: &Path, value: &Value) {
    if let Ok(mut file) = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dir.join("failure.json"))
    {
        let _ = serde_json::to_writer_pretty(&mut file, value);
        let _ = file.sync_all();
    }
}

pub(crate) fn main(cfg: &RunConfig) -> ExitCode {
    let dir = cfg.artifacts.clone();
    if let Err(e) = fs::create_dir_all(&dir) {
        eprintln!("release-soak: create {}: {e}", dir.display());
        return ExitCode::FAILURE;
    }
    let hook_dir = dir.clone();
    std::panic::set_hook(Box::new(move |panic| {
        first_failure(
            &hook_dir,
            &json!({"kind": "panic", "message": panic.to_string()}),
        );
        eprintln!("release-soak panic: {panic}");
    }));
    eprintln!("release-soak: artifacts in {}", dir.display());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("client runtime");
    let result = tokio::task::LocalSet::new().block_on(&runtime, run(cfg));
    match result {
        Ok(summary) => {
            let _ = fs::write(
                dir.join("success.json"),
                serde_json::to_vec_pretty(&summary).unwrap_or_default(),
            );
            eprintln!(
                "release-soak: PASS ({})",
                dir.join("success.json").display()
            );
            ExitCode::SUCCESS
        }
        Err(failure) => {
            first_failure(&dir, &failure);
            eprintln!("release-soak: FAIL: {}", failure["message"]);
            eprintln!("release-soak: see {}", dir.join("failure.json").display());
            ExitCode::FAILURE
        }
    }
}

async fn run(cfg: &RunConfig) -> Result<Value, Value> {
    let fail = |message: String| json!({"kind": "setup", "message": message});
    let metrics =
        File::create(cfg.artifacts.join("metrics.jsonl")).map_err(|e| fail(e.to_string()))?;
    let mut out = Artifacts {
        dir: cfg.artifacts.clone(),
        metrics,
    };
    // The socket's temp dir sits outside the artifacts: macOS caps a UDS
    // path near 104 bytes.
    let runtime_dir = tempfile::Builder::new()
        .prefix("phux-soak-")
        .tempdir()
        .map_err(|e| fail(e.to_string()))?;
    let (mut server, mut transports) = link::reach_server(cfg, runtime_dir.path()).map_err(fail)?;
    let mut participants =
        participant::launch(cfg, server.as_ref(), runtime_dir.path()).map_err(fail)?;
    // Only as many transports as active clients, so each one is dialed.
    transports.truncate(cfg.clients - 1);
    let labels: Vec<_> = transports.iter().map(Transport::label).collect();
    out.write(
        "config.json",
        &json!({
            "duration_s": cfg.duration.as_secs(),
            "clients": cfg.clients,
            "stalled_client": cfg.clients - 1,
            "rate_lines_per_s": cfg.rate,
            "stall_s": cfg.stall.as_secs(),
            "reconnect_every_s": cfg.reconnect_every.as_secs(),
            "sample_every_s": cfg.sample_every.as_secs_f64(),
            "transports": labels,
            "connect": cfg.connect.as_ref().map(|r| r.addr.to_string()),
            "server_pid": server.as_ref().map(|s| s.announce.pid),
            "server_dir": runtime_dir.path(),
            "participants": {"rune": cfg.rune, "rune_phone": cfg.rune_phone, "browser": cfg.browser},
            "limits": cfg.limits,
        }),
    )
    .map_err(fail)?;

    let fleet = Rc::new(Fleet {
        clients: RefCell::new(Vec::new()),
        failure: RefCell::new(None),
        milestones: RefCell::new([0; MILESTONES.len()]),
        front: Cell::new(0),
        history_rows: Cell::new(None),
        wake: Notify::new(),
    });
    let mut tasks = Vec::new();
    for index in 0..cfg.clients {
        let stalled = index == cfg.clients - 1;
        // The stalled client dials the first transport (UDS locally): its
        // small socket buffers let a stall lap the server's output ring, so
        // recovery goes through a tombstone and a fresh generation.
        let slot = if stalled { 0 } else { index % transports.len() };
        let plan = Plan {
            index,
            transport: transports[slot].clone(),
            stalled,
            reconnect_every: cfg.reconnect_every,
            stall: cfg.stall,
            limits: cfg.limits,
        };
        fleet.clients.borrow_mut().push(ClientStatus {
            transport: plan.transport.label(),
            stalled_role: plan.stalled,
            ..ClientStatus::default()
        });
        tasks.push(tokio::task::spawn_local(client::run(
            plan,
            Rc::clone(&fleet),
        )));
    }
    let result = monitor(
        cfg,
        &fleet,
        server.as_mut(),
        &mut participants,
        &mut out,
        &labels,
    )
    .await;
    for task in tasks {
        task.abort();
    }
    let participants: Vec<_> = participants.iter().map(Participant::snapshot).collect();
    match result {
        Ok(summary) => {
            drop(server);
            drop(runtime_dir);
            Ok(summary)
        }
        Err((message, rss)) => {
            // Keep the server's state dir for the post-mortem.
            let kept = runtime_dir.keep();
            Err(json!({
                "kind": "check",
                "message": message,
                "server_dir": kept,
                "rss": rss,
                "fleet": fleet.snapshot(),
                "participants": participants,
            }))
        }
    }
}

async fn monitor(
    cfg: &RunConfig,
    fleet: &Fleet,
    mut server: Option<&mut ServerChild>,
    participants: &mut [Participant],
    out: &mut Artifacts,
    transports: &[&str],
) -> Result<Value, (String, Value)> {
    let started = Instant::now();
    let deadline = started + cfg.duration;
    let warm_up = (cfg.duration / 10).clamp(Duration::from_secs(20), Duration::from_mins(30));
    let checkpoint_every = if cfg.duration < Duration::from_secs(600) {
        Duration::from_secs(10)
    } else {
        Duration::from_secs(60)
    };
    let mut next_checkpoint = started + checkpoint_every;
    let (mut server_rss, mut client_rss) = (RssTrack::default(), RssTrack::default());
    let mut fronts: VecDeque<(Instant, u64)> = VecDeque::new();
    let mut tick = tokio::time::interval(cfg.sample_every);
    let l = &cfg.limits;
    loop {
        tokio::select! {
            () = fleet.wake.notified() => {}
            _ = tick.tick() => {}
        }
        let now = Instant::now();
        let rss = |s: &RssTrack, c: &RssTrack| json!({"server": s, "client": c});
        let fail = |message: String, s: &RssTrack, c: &RssTrack| (message, rss(s, c));
        if let Some(message) = fleet.failure.borrow().clone() {
            return Err(fail(message, &server_rss, &client_rss));
        }
        let warmed = now >= started + warm_up;
        let server_kib = match server.as_deref_mut() {
            Some(child) => {
                if let Ok(Some(status)) = child.child.try_wait() {
                    let message = format!("server exited early: {status}");
                    return Err(fail(message, &server_rss, &client_rss));
                }
                let kib = rss_kib(child.announce.pid).and_then(|k| {
                    server_rss
                        .push("server", k, warmed, l.server_rss_mib, l)
                        .map(|()| k)
                });
                Some(kib.map_err(|e| fail(e, &server_rss, &client_rss))?)
            }
            None => None,
        };
        let client_kib = rss_kib(std::process::id())
            .and_then(|k| {
                client_rss
                    .push("client", k, warmed, l.client_rss_mib, l)
                    .map(|()| k)
            })
            .map_err(|e| fail(e, &server_rss, &client_rss))?;
        let target = check_progress(fleet, &mut fronts, now, l)
            .map_err(|e| fail(e, &server_rss, &client_rss))?;
        for p in participants.iter_mut() {
            p.check(now, target, warmed, l)
                .map_err(|e| fail(e, &server_rss, &client_rss))?;
        }
        let shown: Vec<_> = participants.iter().map(Participant::snapshot).collect();
        let elapsed = (now - started).as_secs_f64();
        let _ = out.metric(&json!({
            "elapsed_s": elapsed,
            "server_rss_kib": server_kib,
            "client_rss_kib": client_kib,
            "front_seq": fleet.front(),
            "participants": shown,
        }));
        let snapshot = || {
            let mut s = fleet.snapshot();
            s["elapsed_s"] = elapsed.into();
            s["rss"] = rss(&server_rss, &client_rss);
            s["participants"] = shown.clone().into();
            s
        };
        if now >= next_checkpoint || now >= deadline {
            next_checkpoint = now + checkpoint_every;
            let _ = out.write("checkpoint.json", &snapshot());
        }
        if now >= deadline {
            let summary = snapshot();
            return coverage(cfg, fleet, transports)
                .and_then(|()| {
                    participants
                        .iter()
                        .try_for_each(Participant::ever_showed_output)
                })
                .map(|()| summary)
                .map_err(|e| fail(e, &server_rss, &client_rss));
        }
    }
}

/// Live, caught-up clients must keep advancing and stay near the front.
/// Returns the front a convergence period ago, once there is one.
fn check_progress(
    fleet: &Fleet,
    fronts: &mut VecDeque<(Instant, u64)>,
    now: Instant,
    l: &Limits,
) -> Result<Option<u64>, String> {
    let convergence = Duration::from_millis(u64::try_from(l.convergence_ms).unwrap_or(u64::MAX));
    let idle = Duration::from_millis(u64::try_from(l.idle_ms).unwrap_or(u64::MAX));
    fronts.push_back((now, fleet.front()));
    while fronts.len() > 2 && fronts[1].0 + convergence <= now {
        fronts.pop_front();
    }
    let target = fronts
        .iter()
        .rev()
        .find(|(at, _)| *at + convergence <= now)
        .map(|(_, seq)| *seq);
    for (i, s) in fleet.clients.borrow().iter().enumerate() {
        if s.state != State::Live || !s.caught_up {
            continue;
        }
        if let Some(target) = target
            && s.content_seq < target
        {
            return Err(format!(
                "client {i} ({}) failed to converge: at SQ{} while the fleet was at SQ{target} {convergence:?} ago",
                s.transport, s.content_seq
            ));
        }
        if s.last_progress.is_some_and(|at| now - at > idle) {
            return Err(format!(
                "client {i} ({}) saw no new output for over {idle:?} while live",
                s.transport
            ));
        }
    }
    Ok(target)
}

/// The run exercised what it claims, given its length.
fn coverage(cfg: &RunConfig, fleet: &Fleet, transports: &[&str]) -> Result<(), String> {
    let long_enough = |d: Duration| cfg.duration >= d;
    let clients = fleet.clients.borrow();
    for t in transports {
        if !clients
            .iter()
            .any(|s| s.transport == *t && s.output_bytes > 0)
        {
            return Err(format!("no client carried output over {t}"));
        }
    }
    for (i, s) in clients.iter().enumerate() {
        if s.content_seq == 0 {
            return Err(format!("client {i} never saw live output"));
        }
        if !s.stalled_role && s.history_walks == 0 {
            return Err(format!("client {i} never completed a history walk"));
        }
        if !s.stalled_role && long_enough(cfg.reconnect_every * 3) && s.connects < 2 {
            return Err(format!("client {i} never reconnected"));
        }
        if s.stalled_role && long_enough(cfg.stall * 3) && s.stall_cycles == 0 {
            return Err(format!("stalled client {i} never completed a stall cycle"));
        }
    }
    if long_enough(cfg.reconnect_every * 8) {
        let cuts = *fleet.milestones.borrow();
        if let Some(missed) = cuts.iter().position(|n| *n == 0) {
            return Err(format!("no reconnect was cut at {}", MILESTONES[missed]));
        }
    }
    Ok(())
}
