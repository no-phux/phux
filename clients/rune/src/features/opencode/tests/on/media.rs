//! Media in the timeline: a prompt's image draws as its picture once it is
//! decoded off the window's thread, holding its place until then, and a
//! file the timeline can't draw shows as a card with its name.

use opencode_kit::client::data_url;
use opencode_kit::model::parse_message;
use serde_json::json;
use std::sync::{Arc, mpsc};

use super::attach::gradient;
use super::*;

/// A prompt carrying an image, a PDF and a zip, as OpenCode sends it.
fn with_files(rt: &mut Runtime<Desk>, id: &str) {
    let file = |name: &str, mime: &str, bytes: &[u8]| json!({ "type": "file", "name": name, "mime": mime, "uri": data_url(mime, bytes) });
    let message = json!({
        "id": id,
        "type": "user",
        "text": "Here is the screenshot, the spec and the build.",
        "time": { "created": 1_700_000_100_000_i64 },
        "files": [
            file("screenshot.png", "image/png", &gradient(480, 320)),
            file("spec.pdf", "application/pdf", b"%PDF-1.4\n%%EOF\n"),
            file("build.zip", "application/zip", b"PK\x03\x04"),
        ],
    });
    let message = parse_message(&message).expect("a user message");
    rt.update(|d, _| {
        let _ = d.features.opencode.merge(NATIVE.to_owned(), vec![message]);
    });
}

/// Whether the prompt's image is decoded and ready to draw.
fn pictured(desk: &Desk, id: &str) -> bool {
    let files = opencode_kit::model::user_files(id);
    let media = &desk.features.opencode.view.media;
    files
        .first()
        .and_then(|f| media.image_sized(f, 264.0))
        .is_some_and(|img| img.is_ready() && img.error().is_none())
}

#[test]
fn a_prompts_image_decodes_off_the_frame_and_other_files_show_their_names() {
    const PROMPT: &str = "msg_zz_media_worker";
    let (_replica, mut rt) = timeline(true);
    let (woke, wakeups) = mpsc::channel();
    rt.update(|d, _| {
        d.features.opencode.view.media.set_waker(Arc::new(move || {
            let _ = woke.send(std::thread::current().id());
        }));
    });
    with_files(&mut rt, PROMPT);
    rt.frame(rt.clock + 0.25);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.label.as_deref() == Some("screenshot.png")),
        "the image's place is held"
    );
    let decoder = wakeups
        .recv_timeout(Duration::from_secs(5))
        .expect("the decoded image wakes the window");
    assert_ne!(decoder, std::thread::current().id());
    until(&mut rt, |desk| pictured(desk, PROMPT));
    let words = texts(&rt);
    assert!(
        words.contains("spec.pdf") && words.contains("PDF"),
        "{words}"
    );
    assert!(words.contains("build.zip"), "{words}");
}

/// A prompt's picture and file cards in the timeline, in dark and light.
#[test]
fn opencode_media_visual_review_frames() {
    const PROMPT: &str = "msg_zz_media_visual";
    for (tag, dark) in [("dark", true), ("light", false)] {
        let (_replica, mut rt) = timeline(dark);
        with_files(&mut rt, PROMPT);
        until(&mut rt, |desk| pictured(desk, PROMPT));
        for _ in 0..4 {
            settle(&mut rt);
        }
        snap(
            &mut rt,
            &format!("opencode-media-{tag}"),
            "a prompt's image, PDF and zip in an OpenCode timeline",
        );
    }
}
