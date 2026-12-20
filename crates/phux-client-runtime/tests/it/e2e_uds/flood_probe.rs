//! Manual probe, not a gate: how smoothly a slow client follows an output
//! flood (bead phux-4hqmt.1). A real server and the runtime the phone uses,
//! joined by a relay that caps server-to-client bytes per second, as a
//! phone link does. Prints distinct frames per second, the longest freeze
//! and how long the screen keeps changing after the flood stops.
//!
//!   cargo test --release -p phux-client-runtime --features engine --test it \
//!     flood_probe -- --ignored --nocapture
//!
//! The flood starts 2 s in; `FLOOD_RATE` (bytes/s, default 3000000) and `FLOOD_SECS` (default 5).

use super::*;

fn env(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

/// Relay `listen` to `server`, pacing server-to-client bytes at `rate`/s.
/// Returns frames and bytes relayed to the client, by frame type byte.
fn throttled_relay(server: std::path::PathBuf, listen: &std::path::Path, rate: u64) -> Tally {
    let relayed = Tally::default();
    let listener = UnixListener::bind(listen).unwrap();
    let count = Arc::clone(&relayed);
    tokio::task::spawn_local(async move {
        while let Ok((client, _)) = listener.accept().await {
            let Ok(upstream) = UnixStream::connect(&server).await else {
                continue;
            };
            let (mut client_read, mut client_write) = client.into_split();
            let (mut upstream_read, mut upstream_write) = upstream.into_split();
            tokio::task::spawn_local(async move {
                let _ = tokio::io::copy(&mut client_read, &mut upstream_write).await;
            });
            let count = Arc::clone(&count);
            tokio::task::spawn_local(async move {
                let mut buf = vec![0u8; 16 * 1024];
                let mut pending = Vec::new();
                let start = Instant::now();
                let mut sent = 0u64;
                loop {
                    let Ok(n) = upstream_read.read(&mut buf).await else {
                        return;
                    };
                    if n == 0 || client_write.write_all(&buf[..n]).await.is_err() {
                        return;
                    }
                    sent += n as u64;
                    // Each frame is a 4-byte big-endian length, then its type byte.
                    pending.extend_from_slice(&buf[..n]);
                    while pending.len() >= 5 {
                        let len =
                            u32::from_be_bytes([pending[0], pending[1], pending[2], pending[3]]);
                        let total = 4 + len as usize;
                        if pending.len() < total {
                            break;
                        }
                        let mut tally = count.lock().expect("tally");
                        let entry = tally.entry(pending[4]).or_default();
                        *entry = (entry.0 + 1, entry.1 + total as u64);
                        drop(tally);
                        pending.drain(..total);
                    }
                    // Hold the link busy for as long as these bytes take.
                    let due = start + Duration::from_secs_f64(sent as f64 / rate as f64);
                    tokio::time::sleep_until(due.into()).await;
                }
            });
        }
    });
    relayed
}

type Tally = Arc<std::sync::Mutex<std::collections::BTreeMap<u8, (u64, u64)>>>;

/// This process's server counters whose names start with `pump.`.
fn pump_counters() -> Vec<(String, u64)> {
    let report = phux_perf::snapshot("server", phux_server::perf::TABLE, Duration::ZERO);
    let json = serde_json::to_value(&report).expect("perf report");
    json["metrics"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let name = m["name"].as_str()?;
            let value = m["value"].as_u64().or_else(|| m["value"]["sum"].as_u64())?;
            name.starts_with("pump.").then(|| (name.to_owned(), value))
        })
        .collect()
}

#[test]
#[ignore = "manual probe: run with --release --ignored --nocapture"]
fn flood_probe() {
    let rate = env("FLOOD_RATE", 3_000_000);
    let secs = env("FLOOD_SECS", 5);
    run_local(async move {
        let live = SpawnedServer::builder().session("main").pty().start();
        let relay = live.socket.with_file_name("relay.sock");
        let relayed = throttled_relay(live.socket.clone(), &relay, rate);
        let mut phone = options();
        phone.control.viewport = (44, 46);
        // Rune's scrollback request (clients/rune/src/desk/sessions.rs).
        phone.control.scrollback_lines = 16_384;
        let client = Runtime::connect(Target::uds(&relay), phone).expect("connect");
        wait_for_status(&client, Status::Attached).await;
        let script = format!("sleep 2; timeout {secs} seq 1 999999999 | cat; sleep 60");
        let request_id = client.with_control(|control| {
            control.spawn_terminal(SpawnRequest {
                command: Some(vec!["/bin/sh".to_owned(), "-c".to_owned(), script]),
                ..SpawnRequest::default()
            })
        });
        let terminal = wait_for_event(&client, "RESOURCE_SPAWNED", |event| match event {
            Event::TerminalSpawned {
                request_id: id,
                terminal_id: Some(terminal_id),
                ..
            } if *id == request_id => Some(terminal_id.clone()),
            _ => None,
        })
        .await;

        let before = pump_counters();
        // Sample the published frame every millisecond off this thread: the
        // server shares it.
        let sampler = {
            let client = client.clone();
            let terminal = terminal.clone();
            std::thread::spawn(move || {
                let start = Instant::now();
                let mut last = None;
                let mut changes = Vec::new();
                while start.elapsed() < Duration::from_secs(secs + 7) {
                    let generation = client.acquire(&terminal).map(|frame| frame.generation);
                    if generation.is_some() && generation != last {
                        changes.push(start.elapsed());
                        last = generation;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                changes
            })
        };
        while !sampler.is_finished() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let changes = sampler.join().expect("sampler");
        // The flood starts after the script's two-second sleep.
        let flood: Vec<f64> = changes
            .iter()
            .map(Duration::as_secs_f64)
            .filter(|t| *t >= 1.9)
            .collect();
        let (first, last) = (flood[0], flood[flood.len() - 1]);
        let gap = flood.windows(2).map(|w| w[1] - w[0]).fold(0.0, f64::max);
        println!(
            "flood_probe rate={rate}B/s frames={} span={:.2}s fps={:.1} maxgap={:.0}ms \
             tail={:.2}s",
            flood.len(),
            last - first,
            flood.len() as f64 / (last - first),
            gap * 1000.0,
            last - first - secs as f64,
        );
        for (kind, (frames, bytes)) in relayed.lock().expect("tally").iter() {
            println!(
                "  frame 0x{kind:02x}: {frames} frames, {:.2} MB",
                *bytes as f64 / 1e6
            );
        }
        for ((name, was), (_, now)) in before.iter().zip(pump_counters()) {
            println!("  {name} +{}", now - was);
        }
        client.close();
        live.stop().await;
    });
}
