//! What the phone says of a computer that does not answer.

use phux_client::blocks::State;

use super::Phone;
use crate::desk::Desk;

/// As the connection tells it once a probe found the host up.
const STOPPED: &str = "the connection to the server broke: studio is up, but phux isn't listening \
    there (studio did not answer within 10s; check that it is up and its network is connected)";

#[test]
fn a_stopped_server_is_told_in_words_that_agree() {
    let mut phone = Phone::new();
    let why = Some(STOPPED.to_owned());
    phone.scene.goes(State::Looking { why });
    phone.turn();
    let said = "phux on studio stopped. Start phux there again, or wait for it to restart.";
    let tree = phone.rt.accessibility_json().to_string();
    assert!(tree.contains(said), "{tree}");
    assert!(!tree.contains("broke"), "{tree}");
    assert!(tree.contains("\"studio. Switch session\""), "{tree}");
    phone.does(Desk::open_phone_sessions);
    let tree = phone.rt.accessibility_json().to_string();
    assert!(tree.contains(&format!("studio. {said}")), "{tree}");
}
