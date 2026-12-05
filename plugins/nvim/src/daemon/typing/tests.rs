use super::*;
use crate::daemon::budget::{Budget, MAX_BYTES};
use crate::input::Parser;
use crate::render::View;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::channel;

fn surface() -> Surface {
    Surface {
        view: View::new(80, 24),
        parser: Parser::default(),
        input_held: Vec::new(),
        grab: None,
        frames: channel().0,
        stream: UnixStream::pair().unwrap().0,
    }
}

#[test]
fn parser_carry_transfers_reservations_to_decoded_delivery() {
    let budget = Budget::default();
    let mut surface = surface();
    let (events, reader) = decode(&mut surface, b"\x1b[", budget.reserve(2).unwrap());
    assert!(events.is_empty());
    drop(reader);
    assert_eq!(budget.retained(), (2, 1));
    let (events, delivery) = decode(&mut surface, b"1;5C", budget.reserve(4).unwrap());
    assert_eq!(events, [Input::Key("<C-Right>".into())]);
    assert!(surface.input_held.is_empty());
    assert_eq!(budget.retained(), (6, 2));
    drop(delivery);
    assert_eq!(budget.retained(), (0, 0));
}

#[test]
fn an_unterminated_escape_sequence_cannot_evade_admission_by_emitting_no_batches() {
    let budget = Budget::default();
    let mut surface = surface();
    let mut first = vec![b'1'; 16384];
    first[..2].copy_from_slice(b"\x1b[");
    let rest = vec![b'1'; 16384];
    for index in 0..MAX_BYTES / 16384 {
        let bytes = if index == 0 { &first } else { &rest };
        let (events, reader) = decode(&mut surface, bytes, budget.reserve(bytes.len()).unwrap());
        assert!(events.is_empty());
        drop(reader);
    }
    assert_eq!(budget.retained(), (MAX_BYTES, 16));
    assert!(matches!(budget.reserve(1), Err(true)));
    drop(surface);
    assert_eq!(budget.retained(), (0, 0));
}
