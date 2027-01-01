use std::{io, path::Path};

use super::*;

fn records(dir: &Path) -> io::Result<Vec<AuditRecord>> {
    read_records(dir)?
        .into_iter()
        .collect::<Result<_, _>>()
        .map_err(|error| io::Error::other(format!("unreadable audit record: {error:?}")))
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

fn append_polling_burst(log: &mut AuditLog, client_id: u64, t: jiff::Timestamp) -> io::Result<()> {
    let rune = Some("phux-rune/0.1.99".to_owned());
    let cli = Some("phux-cli/0.181.0".to_owned());
    log.append_at(local_conn(Kind::ConnectionOpen, client_id), None, true, t)?;
    for (action, client) in [
        ("ARRANGEMENT_GET", rune.clone()),
        ("GET_ORGANIZATION", cli.clone()),
        ("GET_STATE", cli.clone()),
        ("MIRROR_PROVIDE", rune),
    ] {
        log.append_at(local_read(action, None, client_id), client, true, t)?;
    }
    log.append_at(local_conn(Kind::ConnectionClose, client_id), cli, true, t)
}

fn polling_minute(log: &mut AuditLog) -> Result<(), Box<dyn std::error::Error>> {
    let m0_start = "2026-12-20T18:00:01.000Z".parse()?;
    let m0_mid = "2026-12-20T18:00:30.500Z".parse()?;
    let m0_end = "2026-12-20T18:00:59.250Z".parse()?;

    // Simulate a heavy local polling minute: 100 reconnect + read cycles across two clients.
    for i in 0..100_u64 {
        let t = match i {
            0 => m0_start,
            99 => m0_end,
            _ => m0_mid,
        };
        append_polling_burst(log, i + 1, t)?;
    }
    // Change and security records in the same minute are written immediately.
    log.append_at(
        local_read("SET_METADATA", Some("terminal:3"), 1),
        Some("phux-cli/0.181.0".to_owned()),
        true,
        m0_mid,
    )?;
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
    )?;
    Ok(())
}

#[test]
fn local_reads_fold_per_minute_cut_volume_over_90_percent_and_verify()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let mut log = AuditLog::open_with_reads(dir.path(), AuditReads::Summary)?;
    polling_minute(&mut log)?;
    // Crossing the minute boundary flushes minute 0's summaries.
    log.append_at(
        local_read("GET_STATE", Some("terminal:7"), 500),
        Some("phux-mcp/0.181.0".to_owned()),
        true,
        "2026-12-20T18:01:02.000Z".parse()?,
    )?;
    // Shutdown flushes minute 1's summary.
    log.flush_summaries_at("2026-12-20T18:01:15.000Z".parse()?)?;
    drop(log);

    check_polling_log(dir.path())
}

fn check_polling_log(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    check_polling_records(&records(dir)?)?;
    let report = verify_dir(dir)?;
    assert_eq!(report.failure, None);
    assert_eq!(report.records, 9);
    assert!(report.from_genesis);
    Ok(())
}

fn check_polling_records(records: &[AuditRecord]) -> Result<(), &'static str> {
    // 600 local read/connection events + 2 non-read + 1 next-minute read => 9 records total!
    assert_eq!(records.len(), 9, "expected >98% reduction: {records:#?}");
    assert_eq!(records[0].kind, Kind::Command);
    assert_eq!(records[0].action, "SET_METADATA");
    assert_eq!(records[1].kind, Kind::CommandRefused);

    let m0_summaries = &records[2..8];
    assert!(
        m0_summaries
            .iter()
            .all(|r| r.kind == Kind::CommandSummary && r.outcome == Outcome::Allowed)
    );
    let arr = m0_summaries
        .iter()
        .find(|r| r.action == "ARRANGEMENT_GET")
        .ok_or("missing ARRANGEMENT_GET summary")?;
    assert_eq!(arr.detail["client"], "phux-rune/0.1.99");
    assert_eq!(arr.detail["count"], 100);
    assert_eq!(arr.detail["first_ts"], "2026-12-20T18:00:01.000Z");
    assert_eq!(arr.detail["last_ts"], "2026-12-20T18:00:59.250Z");

    let open = m0_summaries
        .iter()
        .find(|r| r.action == "connection.open")
        .ok_or("missing connection.open summary")?;
    assert!(open.detail["client"].is_null());
    assert_eq!(open.detail["count"], 100);

    let last = &records[8];
    assert_eq!(last.kind, Kind::CommandSummary);
    assert_eq!(last.action, "GET_STATE");
    assert_eq!(last.target.as_deref(), Some("terminal:7"));
    assert_eq!(last.detail["client"], "phux-mcp/0.181.0");
    assert_eq!(last.detail["count"], 1);

    Ok(())
}

#[test]
fn remote_and_delegated_reads_never_fold() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let mut log = AuditLog::open_with_reads(dir.path(), AuditReads::Summary)?;
    let now = "2026-12-20T18:05:00.000Z".parse()?;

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
        )?;
    }
    // Mutating GET_PERF (foldable = false) also never folds.
    log.append_at(
        local_read("GET_PERF", None, 42),
        Some("phux-cli/0.181.0".to_owned()),
        false,
        now,
    )?;
    drop(log);

    let records = records(dir.path())?;
    assert_eq!(records.len(), 6);
    assert!(records.iter().all(|r| r.kind == Kind::Command));
    assert_eq!(verify_dir(dir.path())?.failure, None);
    Ok(())
}

#[test]
fn full_mode_writes_every_local_read_with_original_wire_shape()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let mut log = AuditLog::open_with_reads(dir.path(), AuditReads::Full)?;
    let now = "2026-12-20T18:10:00.000Z".parse()?;

    log.append_at(local_conn(Kind::ConnectionOpen, 1), None, true, now)?;
    for entry in [
        local_read("GET_STATE", None, 1),
        local_read("GET_STATE", None, 1),
        local_conn(Kind::ConnectionClose, 1),
    ] {
        log.append_at(entry, Some("phux-cli/0.181.0".to_owned()), true, now)?;
    }
    drop(log);

    let raw = std::fs::read_to_string(dir.path().join(LOG_FILE))?;
    let lines: Vec<&str> = raw.lines().collect();
    assert_eq!(lines.len(), 4);
    assert!(lines[1].starts_with(r#"{"v":1,"seq":1,"ts":"2026-12-20T18:10:00.000Z""#));
    assert!(lines[1].contains(r#""kind":"command","actor":{"credential":null,"principal":null,"subject":null,"on_behalf_of":null,"transport":"local"},"action":"GET_STATE","target":null,"outcome":"allowed","detail":{"client":1},"prev":""#));
    assert!(!raw.contains("command.summary"));
    assert_eq!(verify_dir(dir.path())?.failure, None);
    Ok(())
}

fn captured_reads(mode: AuditReads) -> io::Result<Vec<AuditRecord>> {
    let dir = tempfile::tempdir()?;
    capture_for_test_with_reads(dir.path(), ROTATE_BYTES, mode);
    for client_id in 1..=5_u64 {
        record_with_client(
            local_read("ARRANGEMENT_GET", None, client_id),
            Some("phux-rune/0.1.99".to_owned()),
            true,
        );
    }
    release_test_capture();
    assert_eq!(verify_dir(dir.path())?.failure, None);
    records(dir.path())
}

#[test]
fn sink_release_flushes_summaries_and_full_sink_mode_does_not_fold() -> io::Result<()> {
    let summary_records = captured_reads(AuditReads::Summary)?;
    assert_eq!(summary_records.len(), 1);
    assert_eq!(summary_records[0].kind, Kind::CommandSummary);
    assert_eq!(summary_records[0].detail["count"], 5);
    let full_records = captured_reads(AuditReads::Full)?;
    assert_eq!(full_records.len(), 5);
    assert!(full_records.iter().all(|r| r.kind == Kind::Command));
    Ok(())
}
