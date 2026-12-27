use super::*;

const MINUTE_MS: i64 = 60_000;
/// The contract's cap: every write reaches every watching client. Bounded by
/// construction (fixed series length, capped names), so only checked here.
const MAX_DOCUMENT_BYTES: usize = 16 * 1024;

#[test]
fn macos_sysctl_output_parses() {
    let mut sample = Sample::default();
    parse_sysctl(
        "vm.loadavg: { 1.04 1.51 1.68 }\n\
         hw.ncpu: 18\n\
         vm.swapusage: total = 6144.00M  used = 5015.94M  free = 1128.06M  (encrypted)\n\
         kern.memorystatus_level: 87\n",
        &mut sample,
    );
    assert_eq!(sample.load, Some([1.04, 1.51, 1.68]));
    assert_eq!(sample.cores, Some(18));
    assert_eq!(sample.swap_used_mb, Some(5016));
    assert_eq!(sample.mem_free_pct, Some(87.0));
}

#[test]
fn a_missing_sysctl_key_leaves_only_its_field_empty() {
    let mut sample = Sample::default();
    parse_sysctl(
        "hw.ncpu: 8\nvm.swapusage: total = 0.00M  used = 0.00M  free = 0.00M\n",
        &mut sample,
    );
    assert_eq!(sample.load, None);
    assert_eq!(sample.mem_free_pct, None);
    assert_eq!(sample.cores, Some(8));
    assert_eq!(sample.swap_used_mb, Some(0));
    assert_eq!(
        parse_swapusage("total = 2.00G  used = 1.50G  free = 0.50G"),
        Some(1536)
    );
}

#[test]
fn linux_proc_files_parse() {
    assert_eq!(
        parse_loadavg("0.52 0.58 0.59 1/389 12345\n"),
        Some([0.52, 0.58, 0.59])
    );
    assert_eq!(parse_loadavg(""), None);
    let mut sample = Sample::default();
    parse_meminfo(
        "MemTotal:       16000000 kB\n\
         MemFree:         1000000 kB\n\
         MemAvailable:    4000000 kB\n\
         SwapCached:            0 kB\n\
         SwapTotal:       2097148 kB\n\
         SwapFree:        1048572 kB\n",
        &mut sample,
    );
    assert_eq!(sample.mem_free_pct, Some(25.0));
    assert_eq!(sample.swap_used_mb, Some(1024));
}

#[test]
fn ps_output_gives_the_three_largest_by_name() {
    let top = parse_ps(
        "  4096 /usr/sbin/small\n\
         4641568 /Applications/OrbStack.app/Contents/MacOS/OrbStack Helper\n\
         838176 /opt/homebrew/bin/claude\n\
         828208 phux\n\
         bogus line\n",
    );
    let names: Vec<_> = top.iter().map(|p| (p.name.as_str(), p.mb)).collect();
    assert_eq!(
        names,
        [("OrbStack Helper", 4532), ("claude", 818), ("phux", 808)]
    );
}

#[test]
fn the_ring_keeps_the_newest_week_without_process_lists() {
    let mut history = History::default();
    for i in 0..=i64::try_from(RING_MAX).unwrap() + 5 {
        history.push(Sample {
            t: i,
            top: vec![Process::default()],
            ..Sample::default()
        });
    }
    assert_eq!(history.samples.len(), RING_MAX);
    assert_eq!(history.samples.front().unwrap().t, 6);
    assert!(history.samples.iter().all(|s| s.top.is_empty()));
}

#[test]
fn the_ring_survives_a_save_and_load() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ring.json");
    let mut history = History::default();
    history.push(Sample {
        t: 1,
        load: Some([1.0, 2.0, 3.0]),
        ..Sample::default()
    });
    history.save(&path).unwrap();
    assert_eq!(History::load(&path), history);
    assert!(!path.with_extension("json.tmp").exists());
    assert_eq!(
        History::load(&dir.path().join("missing.json")),
        History::default()
    );
}

#[test]
fn downsampling_keeps_spikes_and_dips() {
    let now = SERIES_WINDOW_MS * 2;
    let mut history = History::default();
    for minute in 0..24 * 60 {
        let t = now - SERIES_WINDOW_MS + (minute + 1) * MINUTE_MS;
        let spike = minute == 100;
        history.push(Sample {
            t,
            load: Some([if spike { 9.5 } else { 1.0 }, 0.0, 0.0]),
            mem_free_pct: Some(if spike { 3.0 } else { 50.0 }),
            ..Sample::default()
        });
    }
    // A sample older than the day is not drawn.
    history.samples.push_front(Sample {
        t: now - SERIES_WINDOW_MS - MINUTE_MS,
        load: Some([99.0, 0.0, 0.0]),
        ..Sample::default()
    });
    let load = history.series(now, |s| s.load.map(|l| l[0]), true);
    let mem = history.series(now, |s| s.mem_free_pct, false);
    assert_eq!(load.len(), SERIES_POINTS);
    // 12 one-minute samples per bucket: minute 100 lands in bucket 8.
    assert_eq!(load[8], Some(9.5));
    assert_eq!(mem[8], Some(3.0));
    assert_eq!(load.iter().flatten().filter(|v| **v < 2.0).count(), 119);
    assert!(load.iter().all(Option::is_some));
    assert_eq!(
        history.series(now, |s| s.agents.map(f64::from), true),
        vec![None; SERIES_POINTS]
    );
}

#[test]
fn a_full_week_publishes_under_the_size_cap() {
    let now = 8 * 24 * 60 * MINUTE_MS;
    let widest = |t| Sample {
        t,
        load: Some([1234.56, 1234.56, 1234.56]),
        cores: Some(u32::MAX),
        mem_free_pct: Some(33.3),
        swap_used_mb: Some(u64::MAX),
        disk_free_gb: Some(123_456.7),
        agents: Some(u32::MAX),
        top: Vec::new(),
    };
    let mut history = History::default();
    for i in 0..RING_MAX {
        history.push(widest(now - i64::try_from(i).unwrap() * MINUTE_MS));
    }
    let mut latest = widest(now);
    latest.top = vec![
        Process {
            name: "x".repeat(MAX_NAME_CHARS),
            mb: u64::MAX,
        };
        TOP_PROCESSES
    ];
    let bytes = document(&"h".repeat(255), &latest, &history);
    assert!(bytes.len() <= MAX_DOCUMENT_BYTES, "{} bytes", bytes.len());
    let doc: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(doc["v"], 1);
    assert_eq!(doc["latest"]["top"].as_array().unwrap().len(), 3);
    assert_eq!(
        doc["series"]["load1"].as_array().unwrap().len(),
        SERIES_POINTS
    );
    assert_eq!(doc["series"]["step_s"], 720);
}
