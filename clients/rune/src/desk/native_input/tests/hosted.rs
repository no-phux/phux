//! Android's keyboard has no `Bridge` in front of the desk: a letter comes as
//! an input method's commit or a plain key, and ⌃ on the key bar holds for both.
use super::*;
use phux_protocol::input::key::{ModSet, PhysicalKey};
use phux_protocol::wire::frame::FrameKind;

#[test]
fn a_latched_control_takes_the_next_letter_of_androids_keyboard() {
    type Send = fn(&mut Desk, &mut rune::Tx);
    let ways: [Send; 2] = [
        |d, tx| {
            hosted_ime(d, &rune::Ime::Commit("c".into()), tx);
        },
        |d, tx| {
            hosted_key(d, &crate::keys::plain(Key::Text("c".into())), tx);
        },
    ];
    for send in ways {
        let (client, mut rt) = crate::test_support::input_fixture();
        let _ = client.take_outbound();
        rt.update(|d, tx| {
            d.phone.ctrl = true;
            send(d, tx);
        });
        let sent: Vec<_> = crate::test_support::sent(&client)
            .into_iter()
            .filter_map(|frame| match frame {
                FrameKind::InputKey { event, .. } => Some(event),
                _ => None,
            })
            .collect();
        assert_eq!(sent.len(), 1, "one chord and no plain letter");
        assert_eq!(
            (sent[0].key, sent[0].mods),
            (PhysicalKey::C, ModSet::CTRL),
            "⌃C"
        );
        assert!(!rt.state.phone.ctrl, "the latch holds for one key");
    }
}
