//! Which window takes a size back (`desk::frame::converge`): the one in
//! use, and never one that is only looking on.

use super::*;

#[test]
fn a_phone_is_in_use_only_for_a_while_after_it_was_used() {
    let (_client, mut rt) = fixture(true);
    let desk = &mut rt.state;
    assert!(desk.focused, "in the foreground");
    desk.clock += 60.0;
    assert!(!desk.in_use(), "lying on the desk");
    desk.reclaim_fits();
    assert!(desk.in_use(), "typed on");
    desk.clock += 60.0;
    assert!(!desk.in_use(), "and put down again");
}
