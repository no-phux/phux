use super::*;

#[test]
fn native_launch_refuses_headless_unpinned_and_cli_managed_servers() {
    let args = vec![
        "phux-rune".into(),
        "--window-script".into(),
        "/tmp/script.json".into(),
    ];
    let mut options = Options::default();
    assert!(validate_launch(&options, &args, false).is_err());
    options.socket = Some("/tmp/owned/s".into());
    assert!(validate_launch(&options, &args, false).is_ok());
    assert!(validate_launch(&options, &args, true).is_err());
    assert!(validate_launch(&options, &[], false).is_err());
    options.phux = Some("/production/phux".into());
    assert!(validate_launch(&options, &args, false).is_err());
}

#[test]
fn native_timer_cancels_without_waiting_for_the_schedule_deadline() {
    let (tx, rx) = mpsc::channel();
    let start = Instant::now();
    assert!(!cancelled_until(&rx, start, 0));
    assert!(tx.send(()).is_ok());
    assert!(cancelled_until(&rx, start, 120_000));
    drop(tx);
    assert!(cancelled_until(&rx, start, 120_000));
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn native_evidence_errors_are_bounded_across_clones() -> Result<(), String> {
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel();
    let output = Output::new(root.path().to_path_buf(), tx);
    for _ in 0..100 {
        output.clone().error("simulated write failure");
    }
    assert_eq!(rx.try_iter().count(), 64);
    let log =
        std::fs::read_to_string(root.path().join("errors.jsonl")).map_err(|e| e.to_string())?;
    assert_eq!(log.lines().count(), 64);
    Ok(())
}

#[test]
fn native_evidence_write_errors_and_missing_frames_are_failures() -> Result<(), String> {
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let plan = Plan {
        output: root.path().to_path_buf(),
        quit_after_ms: 2000,
        captures: vec![plan::Capture {
            at_ms: 500,
            name: "phase".into(),
        }],
        position: None,
        resizes: vec![],
    };
    let (errors_tx, errors) = mpsc::channel();
    let output = Output::new(plan.output.clone(), errors_tx);
    output.pixels("phase", Err(rune::CaptureError::UnsupportedSurface));
    let (stop, _rx) = mpsc::channel();
    let mut guard = Guard {
        plan,
        output,
        errors,
        stop,
        worker: None,
    };
    let error = guard.finish().err().ok_or("missing failure")?;
    assert!(error.contains("surface"));
    assert!(error.contains("phase.png"));
    let status =
        std::fs::read_to_string(root.path().join("status.json")).map_err(|e| e.to_string())?;
    assert!(status.contains("\"completed\": false"));
    Ok(())
}
