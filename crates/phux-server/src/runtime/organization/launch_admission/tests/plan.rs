//! `phux restore --dry-run`'s plan runs the relaunch's own admission.

use super::*;

#[test]
fn the_plan_says_shell_or_why_a_relaunch_is_refused() -> Result<(), Box<dyn std::error::Error>> {
    let (ctx, resource, _) = setup();
    let shell = ctx.state.with_mut(|s| {
        let (_, id) = s
            .create_terminal(
                crate::state::TerminalTarget::NewSession {
                    name: "plain",
                    lifetime: phux_core::SessionLifetime::Persistent,
                },
                phux_core::TerminalLaunch::default(),
                phux_core::ExitPolicy::Retain,
                &phux_core::Actor::owner(),
            )
            .unwrap();
        let record = s.registry().record(id).unwrap().clone();
        s.commit_system(phux_core::Op::ActivationEnded {
            resource: record.key,
            activation: record.activation.unwrap().id,
            state: phux_core::ExecState::Completed,
            outcome: phux_core::Outcome::Unobserved,
            diagnostic: None,
        })
        .unwrap();
        record.key
    });
    let bytes = ctx.state.with(reboot_plan).ok_or("missing reboot plan")?;
    let preview: RebootPlan = serde_json::from_slice(&bytes)?;
    assert_eq!(
        preview.panes[&shell.to_string()].action,
        RebootAction::Shell
    );
    assert_eq!(
        preview.panes[&ow::core_resource_key(&resource).to_string()].action,
        RebootAction::Refused
    );
    let text = String::from_utf8(bytes)?;
    for private in [
        "archived-untrusted-binary",
        "resume-123",
        "EXECUTABLE_INPUT",
    ] {
        assert!(!text.contains(private));
    }
    let plan: serde_json::Value = serde_json::from_slice(&ctx.state.with(restore_plan)).unwrap();
    assert_eq!(plan[shell.to_string()]["action"], "shell");
    let refused = plan[ow::core_resource_key(&resource).to_string()]["refused"]
        .as_str()
        .unwrap();
    assert!(
        refused.contains("won't run this saved command again until you approve it"),
        "{refused}"
    );
    Ok(())
}
