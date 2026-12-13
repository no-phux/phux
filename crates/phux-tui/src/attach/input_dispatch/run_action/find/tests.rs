//! `find-jump`: a hit in a pane that isn't here is reached where it lives.

use phux_protocol::ResourceId;
use phux_protocol::ids::SatelliteHost;
use phux_protocol::wire::frame::{Command, FrameKind};
use toml::Value;

use crate::attach::input_dispatch::test_support::{act, fx, tid};
use crate::layout::ArrangementDoc;

fn satellite_id(host: &str, id: u32) -> ResourceId {
    ResourceId::satellite(SatelliteHost::new(host), id)
}

fn jump(resource: &str, session: Option<&str>) -> phux_config::keybind::ResolvedAction {
    let mut args = vec![
        ("resource", Value::from(resource)),
        ("text", "boom".into()),
        ("nth", Value::Integer(1)),
    ];
    if let Some(session) = session {
        args.push(("session", session.into()));
    }
    act("find-jump", &args)
}

/// A hit on a satellite's pane attaches it through the hub as a window
/// named for its session, and the landing waits for it there.
#[test]
fn a_hit_on_another_machine_opens_its_pane_here() {
    let mut f = fx(ArrangementDoc::single(tid(1)));
    let effects = f.run(&jump("edge/@9", Some("build")));
    assert!(!effects.bell && effects.reattach.is_none());
    let [FrameKind::Command { command, .. }] = effects.command_frames.as_slice() else {
        panic!("expected one command frame: {:?}", effects.command_frames);
    };
    assert_eq!(
        command,
        &Command::attach_terminal(satellite_id("edge", 9), None)
    );
    let names: Vec<_> = f
        .pending_windows
        .values()
        .map(|w| w.name.as_str())
        .collect();
    assert_eq!(names, ["edge/build"]);
    let landing = crate::attach::find::pending_for(Some(&satellite_id("edge", 9)));
    assert_eq!(landing.map(|p| p.nth), Some(1));
}

/// A local pane in no session can't be reached: say so, not just bell.
#[test]
fn an_unreachable_hit_says_why() {
    let mut f = fx(ArrangementDoc::single(tid(1)));
    let effects = f.run(&jump("@42", None));
    assert!(effects.bell && effects.reattach.is_none());
    assert!(f.rename_notice.is_some_and(|line| line.contains("@42")));
}
