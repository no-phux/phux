//! The kind dispatch, its refusals, and the text a document wait matches.

use super::*;

const ALL: [ResourceKind; 7] = [
    ResourceKind::Terminal,
    ResourceKind::AgentSession,
    ResourceKind::AccessibilityTree,
    ResourceKind::PixelSurface,
    ResourceKind::Document,
    ResourceKind::Process,
    ResourceKind::Unknown { tag: 200 },
];

fn doc(content_type: Option<&str>, bytes: &[u8]) -> Document {
    Document {
        seq: 3,
        bytes: bytes.to_vec(),
        content_type: content_type.map(str::to_owned),
    }
}

#[test]
fn a_tree_and_a_text_document_have_text_and_pixels_do_not() {
    let json = doc(None, br#"{"title":"Save"}"#);
    assert_eq!(
        text_of(Kind::Tree, &json).as_deref(),
        Some(r#"{"title":"Save"}"#)
    );
    assert_eq!(text_of(Kind::Surface, &json), None);
    let markdown = doc(Some("text/markdown"), b"# done");
    assert_eq!(
        text_of(Kind::Document, &markdown).as_deref(),
        Some("# done")
    );
    assert_eq!(
        text_of(Kind::Document, &doc(Some("image/png"), b"\x89PNG")),
        None
    );
}

#[test]
fn a_document_reads_back_with_its_text_or_without_one() {
    let markdown = document_json(&doc(Some("text/markdown"), b"# done"));
    assert_eq!(markdown["text"], "# done");
    assert_eq!(markdown["bytes"], 6);
    assert_eq!(markdown["content_type"], "text/markdown");
    let binary = document_json(&doc(Some("application/octet-stream"), b"\0\x01"));
    assert!(binary["text"].is_null());
    assert!(binary["format"].is_null());
}

#[test]
fn control_characters_print_as_signs_and_cannot_act() {
    // OSC 52 (clipboard), a title, a forged OSC 7501, a C1 CSI, DEL.
    let hostile = "ok\x1b]52;c;aGk=\x07 \x1b]0;t\x1b\\ \x1b]7501;x\x07\u{9b}2J\x7f";
    let safe = terminal_safe(hostile);
    assert!(!safe.chars().any(char::is_control), "{safe:?}");
    assert_eq!(safe, "ok␛]52;c;aGk=␇ ␛]0;t␛\\ ␛]7501;x␇\u{fffd}2J␡");
    assert_eq!(terminal_safe("a\r\nb\rc\td\n"), "a\nb␍c\td\n");
    assert!(matches!(terminal_safe("plain\ttext\n"), Cow::Borrowed(_)));
}

#[test]
fn terminal_text_is_safe_and_ends_in_a_newline() {
    let markdown = doc(Some("text/markdown"), b"# done\x1b[2J");
    assert_eq!(
        terminal_text(Kind::Document, &markdown).as_deref(),
        Some("# done␛[2J\n")
    );
    let ended = doc(None, b"{}\n");
    assert_eq!(terminal_text(Kind::Tree, &ended).as_deref(), Some("{}\n"));
    assert_eq!(
        terminal_text(Kind::Tree, &doc(None, b"")).as_deref(),
        Some("")
    );
    assert_eq!(terminal_text(Kind::Surface, &ended), None);
}
