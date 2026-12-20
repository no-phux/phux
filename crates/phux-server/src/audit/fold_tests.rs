use super::*;

fn ts(rfc3339: &str) -> jiff::Timestamp {
    rfc3339.parse().expect("valid test timestamp")
}

fn local_read(action: &str, target: Option<&str>, client_id: u64) -> Entry {
    Entry {
        kind: Kind::Command,
        actor: AuditActor::server(),
        action: action.to_owned(),
        target: target.map(str::to_owned),
        outcome: Outcome::Allowed,
        detail: serde_json::json!({ "client": client_id }),
    }
}

fn local_conn(kind: Kind, client_id: u64) -> Entry {
    Entry {
        kind,
        actor: AuditActor::server(),
        action: if kind == Kind::ConnectionOpen {
            "open".to_owned()
        } else {
            "close".to_owned()
        },
        target: None,
        outcome: Outcome::Allowed,
        detail: serde_json::json!({ "client": client_id, "uid": 501, "pid": 1234, "source": null }),
    }
}

fn local_change(action: &str, target: &str) -> Entry {
    Entry {
        kind: Kind::Command,
        actor: AuditActor::server(),
        action: action.to_owned(),
        target: Some(target.to_owned()),
        outcome: Outcome::Allowed,
        detail: serde_json::json!({ "client": 1 }),
    }
}

fn remote_actor(transport: Transport) -> AuditActor {
    AuditActor {
        credential: Some("sha256:aa".to_owned()),
        principal: Some("human".to_owned()),
        subject: Some("alice@example.com".to_owned()),
        on_behalf_of: None,
        transport,
    }
}

#[test]
fn record_classes_separate_security_change_and_read() {
    let owner = AuditActor::server();
    let remote = remote_actor(Transport::Quic);
    let delegated = AuditActor {
        on_behalf_of: Some("owner".to_owned()),
        ..AuditActor::server()
    };

    for kind in [
        Kind::ConnectionRefused,
        Kind::CommandRefused,
        Kind::ApprovalHeld,
        Kind::ApprovalDecided,
        Kind::CredentialAdded,
        Kind::CredentialRemoved,
    ] {
        assert_eq!(
            record_class(kind, "GET_STATE", &owner),
            RecordClass::Security
        );
    }

    for action in [
        "GET_STATE",
        "GET_ORGANIZATION",
        "GET_SCREEN",
        "GET_TERMINAL_STATE",
        "ARRANGEMENT_GET",
        "MIRROR_PROVIDE",
    ] {
        assert_eq!(
            record_class(Kind::Command, action, &owner),
            RecordClass::Read
        );
        assert_eq!(
            record_class(Kind::Command, action, &remote),
            RecordClass::Read
        );
    }

    assert_eq!(
        record_class(Kind::ConnectionOpen, "open", &owner),
        RecordClass::Read
    );
    assert_eq!(
        record_class(Kind::ConnectionClose, "close", &owner),
        RecordClass::Read
    );
    assert_eq!(
        record_class(Kind::ConnectionOpen, "open", &remote),
        RecordClass::Change
    );
    assert_eq!(
        record_class(Kind::ConnectionClose, "close", &delegated),
        RecordClass::Change
    );

    for action in [
        "ATTACH_RESOURCE",
        "SET_METADATA",
        "NATIVE_AGENT",
        "KILL_RESOURCE",
    ] {
        assert_eq!(
            record_class(Kind::Command, action, &owner),
            RecordClass::Change
        );
    }
    assert_eq!(
        record_class(Kind::FileGet, "GET_FILE", &owner),
        RecordClass::Change
    );
    assert_eq!(
        record_class(Kind::FilePut, "PUT_FILE", &owner),
        RecordClass::Change
    );
    assert_eq!(
        record_class(Kind::CommandSummary, "GET_STATE", &owner),
        RecordClass::Read
    );
}

fn append_polling_burst(log: &mut AuditLog, client_id: u64, t: jiff::Timestamp) {
    let rune = Some("phux-rune/0.1.99".to_owned());
    let cli = Some("phux-cli/0.181.0".to_owned());
    log.append_at(local_conn(Kind::ConnectionOpen, client_id), None, true, t)
        .unwrap();
    log.append_at(
        local_read("ARRANGEMENT_GET", None, client_id),
        rune.clone(),
        true,
        t,
    )
    .unwrap();
    log.append_at(
        local_read("GET_ORGANIZATION", None, client_id),
        cli.clone(),
        true,
        t,
    )
    .unwrap();
    log.append_at(
        local_read("GET_STATE", None, client_id),
        cli.clone(),
        true,
        t,
    )
    .unwrap();
    log.append_at(local_read("MIRROR_PROVIDE", None, client_id), rune, true, t)
        .unwrap();
    log.append_at(local_conn(Kind::ConnectionClose, client_id), cli, true, t)
        .unwrap();
}

#[test]
fn local_reads_fold_per_minute_cut_volume_over_90_percent_and_verify() {
    let dir = tempfile::tempdir().unwrap();
    let mut log = AuditLog::open_with_reads(dir.path(), AuditReads::Summary).unwrap();

    let m0_start = ts("2026-12-20T18:00:01.000Z");
    let m0_mid = ts("2026-12-20T18:00:30.500Z");
    let m0_end = ts("2026-12-20T18:00:59.250Z");
    let m1_start = ts("2026-12-20T18:01:02.000Z");

    // Simulate a heavy local polling minute: 100 reconnect + read cycles across two clients.
    for i in 0..100_u64 {
        let t = match i {
            0 => m0_start,
            99 => m0_end,
            _ => m0_mid,
        };
        append_polling_burst(&mut log, i + 1, t);
    }
    // Change and security records in the same minute are written immediately.
    log.append_at(
        local_change("SET_METADATA", "terminal:3"),
        Some("phux-cli/0.181.0".to_owned()),
        true,
        m0_mid,
    )
    .unwrap();
    log.append_at(
        Entry {
            kind: Kind::CommandRefused,
            actor: AuditActor::server(),
            action: "GET_STATE".to_owned(),
            target: None,
            outcome: Outcome::Denied,
            detail: serde_json::json!({ "client": 999 }),
        },
        Some("phux-cli/0.181.0".to_owned()),
        true,
        m0_mid,
    )
    .unwrap();

    // Crossing the minute boundary flushes minute 0's summaries.
    log.append_at(
        local_read("GET_STATE", Some("terminal:7"), 500),
        Some("phux-mcp/0.181.0".to_owned()),
        true,
        m1_start,
    )
    .unwrap();
    // Shutdown flushes minute 1's summary.
    log.flush_summaries_at(ts("2026-12-20T18:01:15.000Z"))
        .unwrap();
    drop(log);

    let records: Vec<AuditRecord> = read_records(dir.path())
        .unwrap()
        .into_iter()
        .map(Result::unwrap)
        .collect();

    // 600 local read/connection events + 2 non-read + 1 next-minute read => 9 records total!
    assert_eq!(records.len(), 9, "expected >98% reduction: {records:#?}");
    assert_eq!(records[0].kind, Kind::Command);
    assert_eq!(records[0].action, "SET_METADATA");
    assert_eq!(records[1].kind, Kind::CommandRefused);

    let m0_summaries: Vec<&AuditRecord> = records[2..8].iter().collect();
    assert!(
        m0_summaries
            .iter()
            .all(|r| r.kind == Kind::CommandSummary && r.outcome == Outcome::Allowed)
    );
    let arr = m0_summaries
        .iter()
        .find(|r| r.action == "ARRANGEMENT_GET")
        .unwrap();
    assert_eq!(arr.detail["client"], "phux-rune/0.1.99");
    assert_eq!(arr.detail["count"], 100);
    assert_eq!(arr.detail["first_ts"], "2026-12-20T18:00:01.000Z");
    assert_eq!(arr.detail["last_ts"], "2026-12-20T18:00:59.250Z");

    let open = m0_summaries
        .iter()
        .find(|r| r.action == "connection.open")
        .unwrap();
    assert!(open.detail["client"].is_null());
    assert_eq!(open.detail["count"], 100);

    let last = &records[8];
    assert_eq!(last.kind, Kind::CommandSummary);
    assert_eq!(last.action, "GET_STATE");
    assert_eq!(last.target.as_deref(), Some("terminal:7"));
    assert_eq!(last.detail["client"], "phux-mcp/0.181.0");
    assert_eq!(last.detail["count"], 1);

    let report = verify_dir(dir.path()).unwrap();
    assert_eq!(report.failure, None);
    assert_eq!(report.records, 9);
    assert!(report.from_genesis);
}

#[test]
fn remote_and_delegated_reads_never_fold() {
    let dir = tempfile::tempdir().unwrap();
    let mut log = AuditLog::open_with_reads(dir.path(), AuditReads::Summary).unwrap();
    let now = ts("2026-12-20T18:05:00.000Z");

    let actors = [
        remote_actor(Transport::Quic),
        remote_actor(Transport::Wss),
        AuditActor::anonymous(Transport::Ssh),
        AuditActor {
            on_behalf_of: Some("owner".to_owned()),
            ..AuditActor::server()
        },
        AuditActor {
            credential: Some("sha256:bb".to_owned()),
            ..AuditActor::server()
        },
    ];
    for (idx, actor) in actors.into_iter().enumerate() {
        log.append_at(
            Entry {
                kind: Kind::Command,
                actor,
                action: "GET_STATE".to_owned(),
                target: None,
                outcome: Outcome::Allowed,
                detail: serde_json::json!({ "client": idx }),
            },
            Some("phux-cli/0.181.0".to_owned()),
            true,
            now,
        )
        .unwrap();
    }
    // Mutating GET_PERF (foldable = false) also never folds.
    log.append_at(
        local_read("GET_PERF", None, 42),
        Some("phux-cli/0.181.0".to_owned()),
        false,
        now,
    )
    .unwrap();
    drop(log);

    let records: Vec<AuditRecord> = read_records(dir.path())
        .unwrap()
        .into_iter()
        .map(Result::unwrap)
        .collect();
    assert_eq!(records.len(), 6);
    assert!(records.iter().all(|r| r.kind == Kind::Command));
    assert_eq!(verify_dir(dir.path()).unwrap().failure, None);
}

#[test]
fn full_mode_writes_every_local_read_with_original_wire_shape() {
    let dir = tempfile::tempdir().unwrap();
    let mut log = AuditLog::open_with_reads(dir.path(), AuditReads::Full).unwrap();
    let now = ts("2026-12-20T18:10:00.000Z");

    log.append_at(local_conn(Kind::ConnectionOpen, 1), None, true, now)
        .unwrap();
    log.append_at(
        local_read("GET_STATE", None, 1),
        Some("phux-cli/0.181.0".to_owned()),
        true,
        now,
    )
    .unwrap();
    log.append_at(
        local_read("GET_STATE", None, 1),
        Some("phux-cli/0.181.0".to_owned()),
        true,
        now,
    )
    .unwrap();
    log.append_at(
        local_conn(Kind::ConnectionClose, 1),
        Some("phux-cli/0.181.0".to_owned()),
        true,
        now,
    )
    .unwrap();
    drop(log);

    let raw = std::fs::read_to_string(dir.path().join(LOG_FILE)).unwrap();
    let lines: Vec<&str> = raw.lines().collect();
    assert_eq!(lines.len(), 4);
    assert!(lines[1].starts_with(r#"{"v":1,"seq":1,"ts":"2026-12-20T18:10:00.000Z""#));
    assert!(lines[1].contains(r#""kind":"command","actor":{"credential":null,"principal":null,"subject":null,"on_behalf_of":null,"transport":"local"},"action":"GET_STATE","target":null,"outcome":"allowed","detail":{"client":1},"prev":""#));
    assert!(!raw.contains("command.summary"));
    assert_eq!(verify_dir(dir.path()).unwrap().failure, None);
}

#[test]
fn sink_release_flushes_summaries_and_full_sink_mode_does_not_fold() {
    let summary_dir = tempfile::tempdir().unwrap();
    capture_for_test_with_reads(summary_dir.path(), ROTATE_BYTES, AuditReads::Summary);
    for client_id in 1..=5_u64 {
        emit_for_client(
            Kind::Command,
            AuditActor::server(),
            "ARRANGEMENT_GET",
            None,
            Outcome::Allowed,
            serde_json::json!({ "client": client_id }),
            Some("phux-rune/0.1.99".to_owned()),
            true,
        );
    }
    release_test_capture();
    let summary_records: Vec<AuditRecord> = read_records(summary_dir.path())
        .unwrap()
        .into_iter()
        .map(Result::unwrap)
        .collect();
    assert_eq!(summary_records.len(), 1);
    assert_eq!(summary_records[0].kind, Kind::CommandSummary);
    assert_eq!(summary_records[0].detail["count"], 5);
    assert_eq!(verify_dir(summary_dir.path()).unwrap().failure, None);

    let full_dir = tempfile::tempdir().unwrap();
    capture_for_test_with_reads(full_dir.path(), ROTATE_BYTES, AuditReads::Full);
    for client_id in 1..=5_u64 {
        emit_for_client(
            Kind::Command,
            AuditActor::server(),
            "ARRANGEMENT_GET",
            None,
            Outcome::Allowed,
            serde_json::json!({ "client": client_id }),
            Some("phux-rune/0.1.99".to_owned()),
            true,
        );
    }
    release_test_capture();
    let full_records: Vec<AuditRecord> = read_records(full_dir.path())
        .unwrap()
        .into_iter()
        .map(Result::unwrap)
        .collect();
    assert_eq!(full_records.len(), 5);
    assert!(full_records.iter().all(|r| r.kind == Kind::Command));
    assert_eq!(verify_dir(full_dir.path()).unwrap().failure, None);
}
