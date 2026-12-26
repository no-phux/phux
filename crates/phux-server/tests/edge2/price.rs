//! What a read costs, counted and not timed.
//!
//! The server has one thread, and whoever types waits for a read that is under
//! way. A count that falls is good news: put the new one here.
//!
//! Nearly all of it is the way from core's record to the wire's, through JSON.

use bytes::BytesMut;
use phux_core::block::Reach;
use phux_perf::alloc;
use phux_protocol::v2::server::{SessionViewed, ToClient};
use phux_server::edge2::Viewer;

use crate::host::{Host, session};

#[global_allocator]
static ALLOC: alloc::Counting = alloc::Counting::system();

/// Allocations to read a session of so many blocks and write the answer. The
/// fewest of a few, because the harness has threads of its own.
fn read(blocks: usize) -> u64 {
    let mut host = Host::new();
    let (key, _) = session(&mut host, "many", &vec![Reach::Granted; blocks]);
    let once = || {
        let before = alloc::stats().unwrap().allocs;
        let view = host.moment().session(key, &Viewer::owner());
        let answer = ToClient::from(SessionViewed {
            request_id: 1,
            view: Box::new(view.unwrap().unwrap()),
            more: None,
        });
        answer.encode(&mut BytesMut::new()).unwrap();
        alloc::stats().unwrap().allocs - before
    };
    (0..5).map(|_| once()).min().unwrap()
}

#[test]
fn a_block_adds_so_many_allocations_to_a_read_of_its_session() {
    alloc::enable();
    let each = (read(200) - read(100)) / 100;
    assert!(each <= 270, "{each} for each block");
}
