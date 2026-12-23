//! Pairing a phone without a tailnet, against a stub `phux` that records
//! what it was asked.

use std::time::{Duration, Instant};

use super::runtime;
use crate::desk::SettingsCategory as Category;

/// No tailnet: "Pair without Tailscale" asks the CLI for an iroh code, and
/// the code says the phone reaches this computer directly.
#[test]
fn pairing_without_a_tailnet_mints_an_iroh_code() {
    let dir = tempfile::tempdir().unwrap();
    let args = dir.path().join("args");
    let stub = dir.path().join("phux");
    let doc = format!(
        r#"{{"connect_link":"https://phux.sh/connect?iroh=iroh://{}&ca=x#token=t","credential_id":"c1"}}"#,
        "ab".repeat(32)
    );
    crate::test_support::script(
        &stub,
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\nprintf '%s' '{doc}'\n",
            args.display()
        ),
    );

    let mut desk = crate::test_support::window();
    desk.settings_open = true;
    desk.launch.phux = Some(stub);
    desk.settings_category(Category::RemoteHosts);
    desk.settings_ui.pairing.code = Some(Err(
        "phux made no link a phone can open: the server has no address to give it".to_owned(),
    ));
    let mut rt = runtime(desk);
    assert!(rt.find("pair-direct").is_some());
    rt.update(|d, _| d.pair_directly());
    let deadline = Instant::now() + Duration::from_secs(10);
    while !matches!(rt.state.settings_ui.pairing.code, Some(Ok(_))) {
        assert!(
            Instant::now() < deadline,
            "no code: {:?} minting={}",
            rt.state.settings_ui.pairing.code,
            rt.state.settings_ui.pairing.minting
        );
        std::thread::sleep(Duration::from_millis(20));
        rt.update(|d, tx| {
            d.poll(1.0, tx);
        });
    }
    let asked = std::fs::read_to_string(&args).unwrap();
    assert!(asked.lines().any(|arg| arg == "--iroh"), "{asked}");
    assert!(asked.lines().any(|arg| arg == "--enroll"), "{asked}");
    rt.frame(0.0);
    let tree = rt.accessibility_json().to_string();
    assert!(tree.contains("finds this computer by its key"), "{tree}");
}
