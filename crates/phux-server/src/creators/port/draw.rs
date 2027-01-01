//! Ask a stream for a new picture after it lost what waited.

use std::rc::Weak;
use std::sync::Arc;
use std::time::Duration;

use phux_resource::creator::{RunAt, Tag};

use super::{Inner, shared};
use crate::creators::said::Queue;

/// How long to wait before a picture is asked for again: first, and at most.
const DRAW_AGAIN: [Duration; 2] = [Duration::from_millis(10), Duration::from_secs(1)];

/// How often a run may be missing before its stream is given up. One that is
/// just starting is not held yet.
const MISSING: u32 = 10;

/// Ask for every new picture a stream needs, as long as the creator is held.
pub(super) async fn draw_all(queue: Arc<Queue>, inner: Weak<Inner>) {
    loop {
        let (at, output) = match queue.next_blank() {
            Some(blank) => blank,
            None if inner.strong_count() == 0 => return,
            None => {
                queue.blanked().await;
                continue;
            }
        };
        // One slow block keeps no other from its picture.
        tokio::task::spawn_local(draw(queue.clone(), inner.clone(), at, output));
    }
}

/// Start a stream over from a new picture, after it lost what waited.
async fn draw(queue: Arc<Queue>, inner: Weak<Inner>, at: RunAt, output: Tag) {
    let [mut wait, longest] = DRAW_AGAIN;
    let mut missing = 0;
    // Neither asking nor waiting keeps the creator alive.
    while let Some(asked) = inner.upgrade().map(|inner| inner.picture(at, &output)) {
        if let Some((io, view)) = asked {
            let cut = shared(io.view(view).await).ok();
            if cut.is_some_and(|cut| queue.start_over(at, &output, cut)) {
                return;
            }
        } else {
            missing += 1;
            if missing > MISSING {
                queue.forget(at, &output);
                return;
            }
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(longest);
    }
}
