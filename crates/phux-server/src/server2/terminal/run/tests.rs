use bytes::Bytes;
use phux_resource::ResourceOutput;
use tokio::sync::broadcast;

use super::missed;

fn said(output: &broadcast::Sender<ResourceOutput>, seqs: std::ops::RangeInclusive<u64>) {
    for seq in seqs {
        let live = ResourceOutput::Live {
            seq,
            bytes: Bytes::from(seq.to_string()),
            at: std::time::Instant::now(),
        };
        drop(output.send(live));
    }
}

/// The engine drew after it had said more than was passed on.
#[test]
fn what_was_said_before_a_picture_was_drawn_is_passed_on_once() {
    let (output, mut heard) = broadcast::channel(16);
    said(&output, 2..=5);
    assert_eq!(missed(&mut heard, 2, 4), ["3", "4"]);
    assert_eq!(missed(&mut heard, 4, 4), [""; 0]);
    assert_eq!(missed(&mut heard, 4, 5), ["5"]);
}

/// Something was lost, so what came long after that is not heard.
#[test]
fn nothing_is_passed_on_after_a_gap() {
    let (output, mut heard) = broadcast::channel(4);
    said(&output, 1..=9);
    assert_eq!(missed(&mut heard, 0, 9), [""; 0]);
}
