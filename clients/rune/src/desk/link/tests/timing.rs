//! Connection deadlines and their exact clock boundaries.

use super::super::BANNER_AFTER;
use super::{Banner, Duration, Instant, ResourceId, desk, embedded, pane, stale, topology};

#[test]
fn a_failed_open_keeps_its_clock_so_a_gone_terminal_is_given_up() {
    let mut desk = desk();
    let client = embedded();
    let asked = Instant::now().checked_sub(Duration::from_secs(60)).unwrap();
    desk.connection.topology = Some(topology(vec![pane(1, 1, None)]));
    // Listed but not openable yet: still wanted, and no younger.
    desk.connection.wanted = Some((ResourceId::local(1), asked));
    desk.open_wanted(&client);
    assert_eq!(desk.connection.wanted.as_ref().map(|w| w.1), Some(asked));
    // Gone past the grace: let go.
    desk.connection.topology = Some(topology(Vec::new()));
    desk.open_wanted(&client);
    assert_eq!(desk.connection.wanted, None);
}

#[test]
fn controlled_clock_shows_the_banner_at_the_exact_outage_threshold() {
    let mut desk = stale(embedded());
    let epoch = Instant::now()
        .checked_sub(Duration::from_secs(3600))
        .unwrap();
    desk.link.use_clock(epoch);
    desk.link.down_since = Some(epoch);
    desk.set_clock(BANNER_AFTER.as_secs_f64() - 1e-9);
    assert!(desk.banner().is_none());
    desk.set_clock(BANNER_AFTER.as_secs_f64());
    assert!(matches!(desk.banner(), Some(Banner::Reconnecting(_))));
    desk.link.down_for(BANNER_AFTER);
    assert_eq!(desk.link.down_since, Some(epoch));
    assert!(matches!(desk.banner(), Some(Banner::Reconnecting(_))));
}
