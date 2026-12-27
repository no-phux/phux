//! `HELLO.LAG_SCREENS` against a real server (bead phux-4hqmt.1): a flood
//! shows as row diffs, and the stream returns to native with the exact screen.

use super::*;

/// How often the server went over to screens, by its own count.
fn screens_entered(server: &OldServer) -> u64 {
    let report: serde_json::Value =
        serde_json::from_str(&server.phux(&["perf", "--json"]).unwrap()).expect("a perf report");
    let metrics = report["metrics"].as_array().expect("its metrics");
    metrics
        .iter()
        .find(|metric| metric["name"] == "pump.screens")
        .and_then(|metric| metric["value"].as_u64())
        .unwrap_or(0)
}

#[test]
fn a_flood_shows_screens_then_returns_to_the_exact_native_screen() {
    run_local(async move {
        let live = OldServer::start().unwrap();
        let mut lagging = options();
        lagging.control.lag_screens = true;
        let client = Runtime::connect(Target::uds(&live.socket), lagging).expect("connect");
        wait_for_status(&client, Status::Attached).await;
        let entered = screens_entered(&live);
        let script = "sleep 1; seq 1 200000; echo flood-done; sleep 60".to_owned();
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
        let tail = || {
            client.acquire(&terminal).map(|frame| {
                (0..frame.rows)
                    .map(|row| frame.row_text(row).trim_end().to_owned())
                    .filter(|row| !row.is_empty())
                    .collect::<Vec<_>>()
            })
        };
        let ends_the_flood = |rows: &[String]| {
            rows.ends_with(&[
                "199999".to_owned(),
                "200000".to_owned(),
                "flood-done".to_owned(),
            ])
        };
        wait_until("the flood's last screen", || {
            tail().is_some_and(|rows| ends_the_flood(&rows))
        })
        .await;
        assert!(
            screens_entered(&live) > entered,
            "the flood never switched to screens"
        );
        // Past the quiet period the native generation replaces the screens,
        // showing the same rows.
        let generation = client.acquire(&terminal).map(|frame| frame.generation);
        wait_until("the native return", || {
            client.acquire(&terminal).map(|frame| frame.generation) != generation
        })
        .await;
        let rows = tail().expect("a published screen");
        assert!(ends_the_flood(&rows), "{rows:?}");
        client.close();
        live.stop().await.unwrap();
    })
    .unwrap();
}
