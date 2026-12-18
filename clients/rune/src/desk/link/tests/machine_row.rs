//! The current machine's row while its link comes up.

use std::time::Instant;

use phux_client_runtime::control::Status;

use super::{Desk, desk, embedded};

/// Coming up is not lost: the machine row says `connecting` in the working
/// tone with no Retry, and offers Retry once the wait is long enough to see.
#[test]
fn a_machine_row_coming_up_is_not_lost() -> Result<(), String> {
    let mut desk = desk();
    desk.connection.client = Some(embedded());
    desk.connection.status = Status::Connecting;
    desk.machines.open = true;
    desk.link.use_clock(Instant::now());
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        (1100.0, 720.0),
        rune::Env::new(false, 1.0),
    );
    rt.frame(0.0);
    rt.frame(1.0);
    let said = |rt: &rune::Runtime<Desk>| {
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("connecting"))
    };
    if !said(&rt) || rt.find("machine-retry").is_some() {
        return Err("connecting shows as lost, with Retry".to_owned());
    }
    rt.state.link.down_for(super::super::BANNER_AFTER);
    rt.frame(2.0);
    if rt.find("machine-retry").is_none() {
        return Err("a slow connection offers Retry".to_owned());
    }
    Ok(())
}
