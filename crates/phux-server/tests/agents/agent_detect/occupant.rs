//! The pane-occupant record the detector publishes: what a list names the
//! pane after.

use phux_protocol::wire::frame::{RESOURCE_AGENT_KEY, RESOURCE_PANE_OCCUPANT_KEY};
use phux_server::LaunchCommand;
use phux_server_testkit::run_local;
use tempfile::TempDir;

use super::{
    DETECT_DEADLINE, Pane, TEST_STARTUP_GRACE, TICK_UNIDENTIFIED, deadline, field,
    shorten_detector_timers,
};

/// The fail-safe: a plain shell painting dialog-shaped text gets a
/// pane-occupant record but never an agent record. An unidentified pane is
/// not an idle agent; it is not an agent.
#[test]
fn a_plain_shell_pane_never_gets_an_agent_record() {
    let _env = shorten_detector_timers();
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let mut cmd = LaunchCommand::new("/bin/sh");
        cmd.args([
            "-c",
            "echo 'Do you want to proceed?'; echo '1. Yes'; sleep 20",
        ]);
        let mut pane = Pane::start(&tmp, cmd, RESOURCE_PANE_OCCUPANT_KEY).await;
        let occupant = pane
            .occupant(deadline(DETECT_DEADLINE))
            .await
            .expect("a plain shell publishes a pane-occupant record");
        // `sh -c` runs a script, not commands typed at it: the pane's
        // program, not its interactive shell.
        assert_eq!(
            (&occupant["foreground"], &occupant["is_pane_shell"]),
            (&"sh".into(), &false.into())
        );

        pane.subscribe(RESOURCE_AGENT_KEY).await;
        let window = TEST_STARTUP_GRACE + TICK_UNIDENTIFIED * 2;
        let record = pane.next_record(deadline(window)).await;
        assert!(
            record.is_none(),
            "no agent in the process group, no record: {record:?}"
        );
    });
}

/// A program phux has no manifest for, run by a shell, declares its name
/// after the pane's occupant was published: the occupant is rewritten with
/// that name, so lists stop calling the pane `sh`.
#[test]
fn a_declared_name_renames_a_hosted_pane() {
    let _env = shorten_detector_timers();
    run_local(async {
        let tmp = TempDir::new().unwrap_or_else(|err| panic!("tempdir: {err}"));
        let mut cmd = LaunchCommand::new("/bin/sh");
        cmd.args(["-c", "echo ready; sleep 20"]);
        let mut pane = Pane::start(&tmp, cmd, RESOURCE_PANE_OCCUPANT_KEY).await;
        let occupant = pane.occupant(deadline(DETECT_DEADLINE)).await;
        assert_eq!(
            occupant.map(|o| field(&o, "foreground")).as_deref(),
            Some("sh")
        );

        pane.set_agent(12, br#"{"name":"fox"}"#).await;
        let end = deadline(DETECT_DEADLINE);
        loop {
            match pane.next_change(RESOURCE_PANE_OCCUPANT_KEY, end).await {
                Some(Some(record)) if field(&record, "foreground") == "fox" => break,
                Some(_) => {}
                None => panic!("the occupant never took the declared name"),
            }
        }
    });
}
