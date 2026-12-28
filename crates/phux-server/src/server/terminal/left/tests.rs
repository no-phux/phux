use phux_core::block::{BlockKey, RunId};
use tokio_util::sync::CancellationToken;

use super::super::asks::Calls;
use super::super::carry::{Going, Turns, carry};
use super::super::signals::Signals;
use super::super::typing;
use super::*;

fn cut(leaves_out: bool) -> Cut {
    Cut {
        format: named(VT),
        size: None,
        after: 7,
        leaves_out,
        body: Vec::new().into(),
    }
}

/// Its terminal is gone, so nothing more can be drawn.
#[tokio::test]
async fn a_program_that_goes_while_it_is_drawn_shows_what_it_left() {
    let gone = TerminalHandle::detached_for_test(80, 24);
    let left = Left {
        usual: cut(true),
        whole: Some(cut(false)),
        text: Kept::default(),
        screen: None,
    };
    let last = Mutex::new(Some(Arc::new(left)));
    let whole = draw_or_left(&gone, &last, 0).await;
    assert_eq!(whole, Some(cut(false)));
    let usual = draw_or_left(&gone, &last, USUAL_HISTORY).await;
    assert_eq!(usual, Some(cut(true)));
    assert_eq!(draw_or_left(&gone, &Mutex::default(), 0).await, None);
}

/// Its terminal is gone before it is told that the program ended.
#[tokio::test(start_paused = true)]
async fn a_program_that_goes_while_it_is_carried_leaves_what_it_showed() {
    let terminal = TerminalHandle::detached_for_test(80, 24);
    let (over, last) = (CancellationToken::new(), Arc::<Mutex<_>>::default());
    let carried = || {
        let run = Going {
            key: (BlockKey::from_bytes([1; 16]), RunId(1)),
            typed: typing::Queue::new(terminal.ordered_input.clone()).0,
            terminal: terminal.clone(),
            question: Arc::default(),
            told: Arc::default(),
            calls: Calls::default(),
            signals: Signals::default(),
            over: over.clone(),
            last: last.clone(),
        };
        carry(run, Turns::default())
    };
    assert!(carried().await.is_err(), "it never ended");
    let ends = async {
        tokio::task::yield_now().await;
        *lock(&last) = Some(Arc::new(Left {
            usual: cut(false),
            whole: None,
            text: Kept::default(),
            screen: None,
        }));
        over.cancel();
    };
    let (while_it_ends, ()) = tokio::join!(carried(), ends);
    for carried in [while_it_ends, carried().await] {
        let format = carried.map(|left| left.map(|left| left.state.format));
        assert_eq!(format, Ok(Some(FORMAT.into())));
    }
}
