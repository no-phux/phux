use super::*;

/// The composer idle, sending and failed, and each dock, in dark and light.
#[test]
fn opencode_compose_visual_review_frames() {
    type Stage = fn(&mut Runtime<Desk>, &Lanes);
    let scenes: [(&str, &str, Stage); 5] = [
        (
            "idle",
            "the composer under the timeline, focused",
            |rt, _| {
                press(rt, "prompt");
            },
        ),
        ("sending", "a prompt on its way to OpenCode", |rt, lanes| {
            *rt.state.composer_edit_mut() = rune::TextEdit::new("Now add the docks");
            rt.update(Desk::composer_send);
            let _ = lanes.taken();
            settle(rt);
        }),
        (
            "failed",
            "a prompt OpenCode turned away, its words back",
            |rt, lanes| {
                *rt.state.composer_edit_mut() = rune::TextEdit::new("Now add the docks");
                rt.update(Desk::composer_send);
                let id = prompt_id(&lanes.taken()[0]);
                let mut error = refused(400, &format!("/api/session/{NATIVE}/prompt"));
                error.kind = WireKind::Status {
                    status: 400,
                    tag: None,
                    message: Some("The model is not available".to_owned()),
                };
                let session = NATIVE.to_owned();
                lanes.say(rt, Incoming::SendFailed { session, id, error });
            },
        ),
        (
            "permission",
            "OpenCode asking to run a command",
            |rt, lanes| {
                lanes.event(rt, "permission.asked", permission("per_1"));
            },
        ),
        (
            "question",
            "OpenCode's question tool asking",
            |rt, lanes| {
                lanes.say(rt, question());
            },
        ),
    ];
    for (tag, dark) in [("dark", true), ("light", false)] {
        for (scene, what, stage) in scenes {
            let (_replica, mut rt, lanes) = writing(dark);
            stage(&mut rt, &lanes);
            // Past every entrance's motion.
            for _ in 0..4 {
                settle(&mut rt);
            }
            snap(
                &mut rt,
                &format!("opencode-compose-{scene}-{tag}"),
                &format!("an OpenCode pane that holds its endpoint: {what}"),
            );
        }
    }
}
