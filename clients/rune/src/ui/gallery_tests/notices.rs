//! The one notification stack with every kind of member at once: an
//! update, the focused pane's question and two toasts, bottom left on a
//! desktop, the notice over the question at a phone stage's top; in the
//! house look's two modes.

use phux_client_runtime::control::Event;
use rune::Runtime;

use super::{GALLERY, Locale, Look, PHONE, paint, settle, window_on};
use crate::desk::{Desk, NoticeKind};

/// The shown terminal's agent asks; an update is staged; toasts arrive.
fn crowd(rt: &mut Runtime<Desk>) -> Result<String, Box<dyn std::error::Error>> {
    let shown = rt
        .state
        .connection
        .shown
        .as_ref()
        .ok_or("a terminal is shown")?;
    let terminal = shown.resource.clone();
    let key = format!("ask-{terminal}");
    rt.update(move |d, _| {
        d.activities.apply(
            &crate::test_support::server::agent_named(terminal.clone(), "claude-2", "blocked"),
            &[],
        );
        d.activities.apply(
            &Event::AgentAsked {
                terminal_id: terminal,
                question_id: "release-review".into(),
                text: "The arm64 build is ready. Run the native input checks before publishing?"
                    .into(),
                suggestions: vec!["Run the checks".into(), "Wait".into()],
                waiting_seconds: None,
                resource: None,
            },
            &[],
        );
        d.updater.install = Ok("/not-an-installed-app".into());
        d.updater.staged = Some("999.0.0".into());
        d.updater.reopen();
        d.say(NoticeKind::Info, "Saved the layout as phux");
        d.say(
            NoticeKind::Error,
            "Couldn't reach devbox. The connection timed out after 10 seconds.",
        );
    });
    settle(rt);
    Ok(key)
}

#[test]
fn gallery_notice_stack_visual_review_frames() -> Result<(), Box<dyn std::error::Error>> {
    let gpu = crate::test_support::gpu();
    for look in [Look::HouseDark, Look::HouseLight] {
        let tag = look.tag();
        for (phone, size) in [(false, GALLERY), (true, PHONE)] {
            let mut rt = window_on(size, look.dark(), look.theme(), Locale::En, phone);
            settle(&mut rt);
            let ask = crowd(&mut rt)?;
            assert!(rt.find(&ask).is_some(), "{tag}: the question shows");
            assert!(rt.find("toast").is_some(), "{tag}: the toast shows");
            let surface = if phone { "phone" } else { "desktop" };
            if !phone {
                assert!(rt.find("update-card").is_some(), "{tag}: the update shows");
            }
            paint(gpu, &mut rt, size, &format!("notice-stack-{surface}-{tag}"));
        }
    }
    Ok(())
}
