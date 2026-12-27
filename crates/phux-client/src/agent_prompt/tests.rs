use phux_protocol::input::paste::PasteEvent;
use phux_protocol::wire::frame::{MAX_APPLY_INPUT_COMMAND_BODY, MAX_APPLY_INPUT_EVENTS};

use super::*;

/// The batch is `[Paste(trusted), Key(Enter)]`, Enter last; text that
/// reads like a key spec (`Enter`) is still pasted as text.
#[test]
fn a_prompt_is_one_trusted_paste_then_enter() {
    let events = prompt_events("Enter");
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(
        events[0],
        InputEvent::Paste(PasteEvent {
            trust: PasteTrust::Trusted,
            data: b"Enter".to_vec(),
        })
    );
    assert!(
        matches!(events[1], InputEvent::Key(_)),
        "Enter must be last: {events:?}"
    );
}

#[test]
fn multiline_prompt_text_is_refused_before_any_round_trip() {
    assert_eq!(
        validate_prompt_text("do this\nthen that"),
        Err(Refusal::MultilineText { newlines: 1 })
    );
    assert_eq!(validate_prompt_text("").unwrap_err(), Refusal::EmptyText);
    assert_eq!(validate_prompt_text("one line"), Ok(()));
}

#[test]
fn the_inline_prompt_ceiling_binds_at_4096_bytes() {
    let at_limit = "x".repeat(MAX_PROMPT_BYTES);
    assert_eq!(validate_prompt_text(&at_limit), Ok(()));

    let over = "x".repeat(MAX_PROMPT_BYTES + 1);
    assert_eq!(
        validate_prompt_text(&over),
        Err(Refusal::TooLarge {
            unit: "bytes",
            measured: MAX_PROMPT_BYTES + 1,
            limit: MAX_PROMPT_BYTES,
            wire: false,
        })
    );
}

/// Key-event text counts toward the body cap, as on the server: a batch
/// whose paste alone fits is refused locally once key text tips it over.
#[test]
fn key_text_counts_toward_the_wire_body_cap() {
    use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};

    let batch = |key_text: Option<&str>| {
        // Header (283) plus two 32-byte per-event allowances.
        let paste_len = MAX_APPLY_INPUT_COMMAND_BODY - (1 + 16 + 264 + 2) - 2 * 32;
        vec![
            InputEvent::Paste(PasteEvent {
                trust: PasteTrust::Trusted,
                data: vec![b'x'; paste_len],
            }),
            InputEvent::Key(KeyEvent {
                action: KeyAction::Press,
                key: PhysicalKey::A,
                mods: ModSet::empty(),
                consumed_mods: ModSet::empty(),
                composing: false,
                text: key_text.map(str::to_owned),
                unshifted_codepoint: None,
            }),
        ]
    };
    assert_eq!(validate_batch(&batch(None)), Ok(()));
    assert_eq!(
        validate_batch(&batch(Some("a"))),
        Err(Refusal::TooLarge {
            unit: "bytes",
            measured: MAX_APPLY_INPUT_COMMAND_BODY + 1,
            limit: MAX_APPLY_INPUT_COMMAND_BODY,
            wire: true,
        })
    );
}

/// Both wire caps are enforced client-side with `wire: true`.
#[test]
fn the_wire_caps_are_enforced_client_side_and_never_split() {
    assert_eq!(validate_batch(&prompt_events(&"x".repeat(4096))), Ok(()));

    let huge = prompt_events(&"x".repeat(MAX_APPLY_INPUT_COMMAND_BODY));
    match validate_batch(&huge) {
        Err(Refusal::TooLarge {
            unit,
            limit,
            wire: true,
            ..
        }) => {
            assert_eq!(unit, "bytes");
            assert_eq!(limit, MAX_APPLY_INPUT_COMMAND_BODY);
        }
        other => panic!("a 64 KiB payload must be refused on the wire cap: {other:?}"),
    }

    let many: Vec<InputEvent> = std::iter::repeat_n(
        InputEvent::Paste(PasteEvent {
            trust: PasteTrust::Trusted,
            data: Vec::new(),
        }),
        MAX_APPLY_INPUT_EVENTS + 1,
    )
    .collect();
    assert_eq!(
        validate_batch(&many),
        Err(Refusal::TooLarge {
            unit: "events",
            measured: MAX_APPLY_INPUT_EVENTS + 1,
            limit: MAX_APPLY_INPUT_EVENTS,
            wire: true,
        })
    );
}
