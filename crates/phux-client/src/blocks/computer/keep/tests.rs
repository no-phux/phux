use std::error::Error;
use std::future::pending;
use std::time::SystemTime;

use phux_protocol::v2::{self as wire, client::Act};

use super::super::{Became, Computer, News, Once};
use super::*;

type Tested = Result<(), Box<dyn Error>>;

fn alone() -> (Computer, Keep) {
    let computer = Computer::new(Arc::new(|| {}));
    let keep = Keep {
        inner: computer.inner.clone(),
        target: Target::quic("127.0.0.1:1"),
        name: "phone".to_owned(),
        tries: Tries::default(),
        before: Cell::default(),
    };
    (computer, keep)
}

fn key() -> Once {
    Once::Input {
        block: wire::BlockRef {
            host: wire::HostKey::from_bytes([2; 16]),
            block: wire::BlockKey::from_bytes([3; 16]),
        },
        run: wire::RunId(5),
        act: Act::Typed,
        input: wire::Opaque::new("terminal.bytes/1", vec![b'a']),
    }
}

fn unsent(computer: &Computer) -> Vec<wire::OperationId> {
    let news = computer.news().into_iter();
    let unsent = news.filter_map(|news| match news {
        News::Became {
            operation,
            how: Became::NotSent(_),
        } => Some(operation),
        _ => None,
    });
    unsent.collect()
}

/// The computer may be switched off for good.
#[tokio::test(start_paused = true)]
async fn what_is_typed_while_it_is_away_is_not_kept_in_silence() -> Tested {
    let (computer, keep) = alone();
    let mut owed = Owed::default();
    let typed = computer.once(key());
    let away = keep.meanwhile(&mut owed, None, pending::<()>());
    assert!(timeout(SEES * 5, away).await.is_err());
    assert!(unsent(&computer).is_empty(), "it may still come back");

    // Another key goes with it: a line without its beginning is another one.
    owed.typed_at(SystemTime::now() - Duration::from_secs(121));
    let next = computer.once(key());
    let away = keep.meanwhile(&mut owed, None, pending::<()>());
    assert!(timeout(SEES * 5, away).await.is_err());
    assert_eq!(unsent(&computer), [typed, next]);
    assert!(owed.is_empty());
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn what_is_typed_for_a_computer_that_is_shut_is_refused_at_once() -> Tested {
    let (computer, keep) = alone();
    let mut owed = Owed::default();
    let before = computer.once(key());
    let begun = Instant::now();
    let away = keep.meanwhile(&mut owed, Some("it runs 1.x"), pending::<()>());
    let types = async {
        tokio::task::yield_now().await;
        let after = computer.once(key());
        tokio::task::yield_now().await;
        after
    };
    let after = tokio::select! {
        biased;
        () = away => return Err("it waits for nothing".into()),
        after = types => after,
    };
    assert_eq!(unsent(&computer), [before, after]);
    assert_eq!(begun.elapsed(), Duration::ZERO);
    Ok(())
}

/// Else the sessions of the computer that leads there would be shown as its.
#[test]
fn a_linked_computer_of_1x_is_refused_and_not_shown_as_1x() {
    let near = Target::quic("127.0.0.1:1");
    assert_eq!(of(&LinkError::Old, &near), State::Old);
    let there = near.behind("mini".to_owned());
    assert_eq!(there.beside_old(), None);
    let state = of(&LinkError::Old, &there);
    assert!(matches!(&state, State::Refused(_)), "{state:?}");
}
