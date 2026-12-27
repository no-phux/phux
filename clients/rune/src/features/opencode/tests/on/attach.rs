//! Files on a prompt: a pasted image and dropped files show as chips, go
//! inside the prompt to the OpenCode server the pane writes to, come back
//! when OpenCode turns the prompt away, and the caps refuse in plain
//! sentences.

use std::path::{Path, PathBuf};

use opencode_kit::client::{Incoming, Write};
use opencode_kit::model::Attachment;
use opencode_pickers::{Kind, PickerHost as _};
use rune::{ClipboardContent, ClipboardImage};
use session_view::composer::ComposerHost;

use super::super::super::why::Unattached;
use super::pickers::picking;
use super::writes::{press, writing};
use super::*;

/// A small gradient, as a PNG.
pub(super) fn png() -> Vec<u8> {
    gradient(96, 64)
}

/// A `w` by `h` gradient, as a PNG.
pub(super) fn gradient(w: u32, h: u32) -> Vec<u8> {
    let mut pixels = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let (x, y) = (
                u8::try_from(x * 96 / w).unwrap_or(u8::MAX),
                u8::try_from(y * 64 / h).unwrap_or(u8::MAX),
            );
            pixels.extend([30 + x * 2, 80 + y * 2, 200 - x, 255]);
        }
    }
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&pixels).unwrap();
    writer.finish().unwrap();
    out
}

fn attached(desk: &Desk) -> Vec<Attachment> {
    desk.features
        .opencode
        .compose
        .attached
        .files(NATIVE)
        .to_vec()
}

fn note(desk: &Desk) -> Option<String> {
    desk.features.opencode.compose.note.get(NATIVE).cloned()
}

fn paste_image(rt: &mut Runtime<Desk>) {
    let image = ClipboardImage::from_png(png()).expect("a PNG");
    rt.paste_content(ClipboardContent::new("").with_image(image));
    settle(rt);
}

/// A scratch folder for one test's files.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "phux-opencode-attach-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn drop_on_pane(rt: &mut Runtime<Desk>, paths: Vec<PathBuf>) {
    let at = rt.find(&format!("opencode-{}", agent())).expect("the pane");
    rt.drop_files(paths, Some(at));
    settle(rt);
}

#[test]
fn a_pasted_image_is_a_chip_and_goes_inside_the_prompt() {
    let (replica, mut rt, lanes) = writing(true);
    let _ = replica.client.take_outbound();
    press(&mut rt, "prompt");
    paste_image(&mut rt);
    let files = attached(&rt.state);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].mime, "image/png");
    assert!(rt.find("attachments-strip").is_some(), "shown as a chip");
    assert!(
        replica.client.take_outbound().is_empty(),
        "nothing went to the phux server"
    );

    // An image alone is a prompt.
    press(&mut rt, "opencode-phone-send");
    let writes = lanes.taken();
    let Some(Write::Send { prompt, .. }) = writes.first() else {
        panic!("a prompt went");
    };
    assert_eq!(prompt.files.len(), 1);
    let inline = prompt.files[0]
        .inline
        .as_ref()
        .expect("its bytes travel inline");
    assert_eq!(inline.mime, "image/png");
    assert_eq!(&*inline.bytes, &*files[0].bytes);
    let body = String::from_utf8(prompt.body_bytes()).unwrap();
    assert!(
        body.contains("data:image/png;base64,"),
        "a data: URL in the body"
    );
    assert!(attached(&rt.state).is_empty(), "taken off the composer");

    // OpenCode turns it away: the image comes back.
    let id = prompt.id.clone().unwrap();
    let error = super::writes::refused(413, &format!("/api/session/{NATIVE}/prompt"));
    let session = NATIVE.to_owned();
    lanes.say(&mut rt, Incoming::SendFailed { session, id, error });
    assert_eq!(attached(&rt.state).len(), 1);

    // Its chip's remove takes it off.
    let identity = session_view::images::identity(&attached(&rt.state)[0]);
    rt.update(|d, _| d.composer_remove_attachment(&identity));
    assert!(attached(&rt.state).is_empty());
}

#[test]
fn a_read_only_pane_takes_no_files() {
    let (_replica, mut rt) = timeline(true);
    let dir = scratch("read-only");
    let notes = write(&dir, "notes.md", b"words");
    drop_on_pane(&mut rt, vec![notes]);
    std::thread::sleep(std::time::Duration::from_millis(50));
    settle(&mut rt);
    assert!(attached(&rt.state).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

fn choose_haiku(desk: &mut Desk, tx: &mut rune::Tx) {
    desk.open_picker(Kind::Model);
    desk.choose_picker_tx("anthropic:haiku", tx);
}

fn haiku_note(what: &'static str) -> String {
    Unattached::Model {
        what,
        model: "Haiku".into(),
    }
    .sentence()
}

#[test]
fn a_model_change_before_send_keeps_the_prompt_or_command_and_its_files() {
    for (text, mime, what) in [
        ("describe this", "image/png", "images"),
        ("/review HEAD", "application/pdf", "PDFs"),
    ] {
        let (_replica, mut rt, lanes) = super::slash::ready_with_commands();
        rt.update(|d, _| {
            *ComposerHost::composer_edit_mut(d) = rune::TextEdit::new(text);
            d.composer_paste_attachment(Attachment {
                mime: mime.into(),
                name: "sample".into(),
                bytes: b"sample".to_vec().into(),
                media: None,
            });
            assert_eq!(attached(d).len(), 1);
        });
        if text.starts_with('/') {
            // A server-side switch omits the model override on the wire.
            lanes.say(&mut rt, super::pickers::info("build", "haiku"));
            assert!(rt.state.picked_choice().1.is_none());
        } else {
            rt.update(choose_haiku);
            assert_eq!(rt.state.picked_choice().1.unwrap().id, "haiku");
        }
        rt.update(Desk::composer_send);
        assert!(lanes.taken().is_empty(), "{text} went to OpenCode");
        assert_eq!(rt.state.composer_edit().text, text);
        assert_eq!(&*attached(&rt.state)[0].bytes, b"sample");
        assert_eq!(note(&rt.state), Some(haiku_note(what)));
        rt.update(|d, tx| {
            d.open_picker(Kind::Model);
            d.choose_picker_tx("anthropic:sonnet", tx);
            d.composer_send(tx);
        });
        let writes = lanes.taken();
        let [Write::Send { prompt, .. }] = writes.as_slice() else {
            panic!("expected one retry");
        };
        assert_eq!(
            prompt.command.as_deref(),
            text.starts_with('/').then_some("review")
        );
        assert_eq!(prompt.files.len(), 1);
        assert_eq!(note(&rt.state), None);
    }
}

fn text_file(name: &str, mb: usize) -> Attachment {
    Attachment {
        mime: "text/plain".to_owned(),
        name: name.to_owned(),
        bytes: vec![b'a' + u8::try_from(mb % 26).unwrap(); mb << 20].into(),
        media: None,
    }
}

#[test]
fn each_cap_refuses_in_its_own_sentence() {
    let (_replica, mut rt, _lanes) = picking(true);
    let paste = |rt: &mut Runtime<Desk>, a: Attachment| {
        rt.update(|d, _| {
            d.composer_paste_attachment(a);
        });
        note(&rt.state)
    };
    assert_eq!(
        paste(&mut rt, text_file("big.txt", 21)),
        Some(Unattached::TooBig("big.txt".into()).sentence())
    );
    assert_eq!(paste(&mut rt, text_file("a.txt", 12)), None);
    assert_eq!(
        paste(&mut rt, text_file("a.txt", 12)),
        Some(Unattached::Again("a.txt".into()).sentence())
    );
    assert_eq!(paste(&mut rt, text_file("b.txt", 13)), None);
    assert_eq!(
        paste(&mut rt, text_file("c.txt", 6)),
        Some(Unattached::TooMuch("c.txt".into()).sentence())
    );
    for n in 0..8 {
        let small = Attachment {
            bytes: format!("file {n}").into_bytes().into(),
            ..text_file(&format!("{n}.txt"), 0)
        };
        assert_eq!(paste(&mut rt, small), None);
    }
    let eleventh = Attachment {
        bytes: b"one too many".to_vec().into(),
        ..text_file("11.txt", 0)
    };
    assert_eq!(
        paste(&mut rt, eleventh),
        Some(Unattached::TooMany.sentence())
    );
    assert_eq!(attached(&rt.state).len(), 10);

    // A model that reads no images takes none.
    rt.update(choose_haiku);
    rt.update(|d, _| {
        let session = NATIVE.to_owned();
        d.features.opencode.compose.attached.take(&session);
    });
    let image = Attachment {
        mime: "image/png".to_owned(),
        name: "shot.png".to_owned(),
        bytes: png().into(),
        media: None,
    };
    assert_eq!(paste(&mut rt, image), Some(haiku_note("images")));
}

#[test]
fn every_refusal_reads_as_one_or_two_plain_sentences() {
    let long = "a-file-name-long-enough-to-need-shortening-in-a-sentence.txt".to_owned();
    let whys = [
        Unattached::TooBig("shot.png".into()),
        Unattached::TooBig(long),
        Unattached::TooMany,
        Unattached::TooMuch("logs.txt".into()),
        Unattached::Again("shot.png".into()),
        Unattached::Model {
            what: "images",
            model: "Claude Haiku 4.5".into(),
        },
        Unattached::Model {
            what: "PDFs",
            model: "GPT-5 mini".into(),
        },
    ];
    let mut seen = std::collections::HashSet::new();
    for why in whys {
        let words = why.sentence();
        assert!(
            seen.insert(words.clone()),
            "{why:?} repeats another: {words}"
        );
        assert!(words.ends_with('.'), "{why:?}: {words}");
        assert!(words.len() <= 160, "{why:?} is long: {words}");
        let sentences = words.matches(". ").count() + 1;
        assert!(sentences <= 2, "{why:?}: {words}");
        for jargon in ["error", "MIME", "inline", "base64", "bytes", "`", "refused"] {
            assert!(!words.contains(jargon), "{why:?} says {jargon}: {words}");
        }
    }
}
