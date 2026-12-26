//! How many pictures may be on their way to a view that says when it has shown
//! one.

use std::collections::VecDeque;
use std::time::Duration;

use tokio::time::Instant;

/// So many always may: one to show, and one on the line meanwhile.
const FEW: usize = 2;

/// So many at most, on a line that is long and has room.
const MOST: usize = 8;

/// What is on its way, and how long the line is.
#[derive(Debug)]
pub(in crate::server2) struct Pace {
    /// The pictures that were sent and not shown yet, and when.
    on_way: VecDeque<(u32, Instant)>,
    most: usize,
    /// How long the quickest took to be sent, shown and answered.
    quickest: Option<Duration>,
    /// There was a newer one that had to wait.
    held: bool,
}

impl Pace {
    pub(in crate::server2) const fn new() -> Self {
        Self {
            on_way: VecDeque::new(),
            most: FEW,
            quickest: None,
            held: false,
        }
    }

    /// Whether another may go. One that may not is sent after an answer.
    pub(super) fn has_room(&mut self) -> bool {
        self.held |= self.on_way.len() >= self.most;
        self.on_way.len() < self.most
    }

    pub(super) fn sent(&mut self, cut: u32) {
        self.on_way.push_back((cut, Instant::now()));
    }

    /// The client has shown this one, and nothing more comes of those before.
    ///
    /// On a long line few pictures on their way are few a second, whatever it
    /// could carry. So there may be more as long as each takes no longer for
    /// that. Once they do they stand in a queue, and it is back to a few.
    pub(super) fn shown(&mut self, cut: u32) {
        let Some(at) = self.on_way.iter().position(|(sent, _)| *sent == cut) else {
            return;
        };
        let Some((_, sent)) = self.on_way.drain(..=at).next_back() else {
            return;
        };
        let took = sent.elapsed();
        let held = std::mem::take(&mut self.held);
        // The first has nothing to be compared with.
        let Some(quickest) = self.quickest else {
            self.quickest = Some(took);
            return;
        };
        self.quickest = Some(quickest.min(took));
        if took > quickest * 2 {
            self.most = FEW;
        } else if held && took <= quickest * 3 / 2 {
            self.most = MOST.min(self.most + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program draws 30 pictures a second, and the client answers each
    /// after `long`, or `each` after the one before if that is later. So many
    /// were shown in the last of ten seconds, and the oldest of them so late.
    async fn plays(long: u64, each: u64) -> (usize, Duration) {
        let mut pace = Pace::new();
        let mut answers: VecDeque<(Instant, u32)> = VecDeque::new();
        let (mut cut, mut waits, mut shown, mut late) = (0, false, 0, Duration::ZERO);
        for ms in 0..10_000 {
            tokio::time::advance(Duration::from_millis(1)).await;
            let now = Instant::now();
            while let Some((_, seen)) = answers.pop_front_if(|(at, _)| *at <= now) {
                if ms >= 9_000 {
                    shown += 1;
                    let sent = pace.on_way.iter().find(|(cut, _)| *cut == seen);
                    late = late.max(sent.map_or(Duration::ZERO, |(_, at)| at.elapsed()));
                }
                pace.shown(seen);
            }
            waits |= ms % 33 == 0;
            if waits && pace.has_room() {
                (cut, waits) = (cut + 1, false);
                pace.sent(cut);
                let after = answers.back().map_or(now, |(at, _)| *at);
                let free = after + Duration::from_millis(each);
                answers.push_back((free.max(now + Duration::from_millis(long + each)), cut));
            }
        }
        (shown, late)
    }

    /// A line of 150 ms with room carries them all, and one that takes 100 ms
    /// for each has two of them and no more.
    #[tokio::test(start_paused = true)]
    async fn a_long_line_is_filled_and_a_slow_one_does_not_fill_up() {
        assert_eq!(plays(150, 1).await, (30, Duration::from_millis(151)));
        assert_eq!(plays(0, 100).await, (10, Duration::from_millis(200)));
        assert_eq!(plays(1, 1).await, (30, Duration::from_millis(2)));
    }
}
