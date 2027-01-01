//! A descriptor is the one that the line names, or none is.

use std::io::{IoSlice, Read as _, Write as _};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream as Plain;

use rustix::cmsg_space;
use rustix::net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags, sendmsg};
use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
use tokio::io::AsyncWriteExt as _;
use tokio::net::UnixStream;

use super::super::hands::{Astray, KEPT_FOR, Kept, MOST_KEPT, give, take};
use super::super::hear::{Deaf, Heard, Lines};
use super::super::words::ToEdge;
use super::Tested;

/// As `give`, with any bytes and any number of descriptors.
fn send(hands: &UnixStream, bytes: &[u8], fds: &[BorrowedFd<'_>]) -> Tested {
    let mut space = [MaybeUninit::uninit(); cmsg_space!(ScmRights(4))];
    let mut with = SendAncillaryBuffer::new(&mut space);
    if !fds.is_empty() {
        assert!(with.push(SendAncillaryMessage::ScmRights(fds)));
    }
    sendmsg(
        hands.as_fd(),
        &[IoSlice::new(bytes)],
        &mut with,
        SendFlags::empty(),
    )?;
    Ok(())
}

/// Whether nobody has the other end of `one` any more.
fn is_closed(mut one: &Plain) -> Tested<bool> {
    one.set_nonblocking(true)?;
    Ok(matches!(one.read(&mut [0]), Ok(0)))
}

#[tokio::test]
async fn it_is_the_one_that_was_given() -> Tested {
    let (server, edge) = UnixStream::pair()?;
    let (mut near, far) = Plain::pair()?;
    give(&server, 7, far.as_fd()).await?;
    let came = take(&edge, 7)?;
    let flags = rustix::io::fcntl_getfd(&came)?;
    assert!(flags.contains(rustix::io::FdFlags::CLOEXEC));
    Plain::from(came).write_all(b"it")?;
    let mut read = [0; 2];
    near.read_exact(&mut read)?;
    assert_eq!(&read, b"it");
    Ok(())
}

/// macOS may close a socket that is open in nothing but a message.
#[tokio::test]
async fn a_copy_stays_open_until_the_other_side_has_its_own() -> Tested {
    let (server, edge) = UnixStream::pair()?;
    let kept = Kept::default();
    let (near, far) = Plain::pair()?;
    let far = OwnedFd::from(far);
    kept.keep(1, &far)?;
    give(&server, 1, far.as_fd()).await?;
    drop((far, take(&edge, 1)?));
    assert!(!is_closed(&near)?);
    kept.took(1);
    assert!(is_closed(&near)?);
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn who_is_not_taken_in_time_hears_that_it_is_over_and_nobody_else() -> Tested {
    let (server, edge) = UnixStream::pair()?;
    let kept = Kept::default();
    let mut near = Vec::new();
    for number in 1..=2 {
        let (here, far) = Plain::pair()?;
        let far = OwnedFd::from(far);
        kept.keep(number, &far)?;
        give(&server, number, far.as_fd()).await?;
        near.push(here);
        drop(tokio::time::timeout(KEPT_FOR * 2 / 3, kept.ages()).await);
    }
    assert!(is_closed(&near[0])? && !is_closed(&near[1])?);
    // Whoever takes it after all gets one that is over, and the next is whole.
    assert!(is_closed(&take(&edge, 1)?.into())?);
    let next = Plain::from(take(&edge, 2)?);
    (&next).write_all(b"here")?;
    assert!(!is_closed(&near[1])?);
    Ok(())
}

#[test]
fn when_so_many_wait_the_next_does_not_go_and_all_others_stay() -> Tested {
    let kept = Kept::default();
    let mut near = Vec::new();
    for number in 1..=MOST_KEPT as u64 {
        let (here, far) = Plain::pair()?;
        kept.keep(number, &far.into())?;
        near.push(here);
    }
    let (here, far) = Plain::pair()?;
    assert!(kept.keep(0, &far.into()).is_err() && is_closed(&here)?);
    for one in &near {
        assert!(!is_closed(one)?);
    }
    kept.took(1);
    assert!(kept.keep(0, &Plain::pair()?.1.into()).is_ok());
    Ok(())
}

#[tokio::test]
async fn one_that_is_not_as_named_is_closed_and_not_taken() -> Tested {
    let (server, edge) = UnixStream::pair()?;
    assert!(matches!(take(&edge, 1), Err(Astray::Missing(1))));

    let (near, far) = Plain::pair()?;
    give(&server, 2, far.as_fd()).await?;
    drop(far);
    let took = take(&edge, 1);
    assert!(matches!(took, Err(Astray::Another { named: 1, came: 2 })));
    assert!(is_closed(&near)?);

    // A number and nothing with it.
    send(&server, &3_u64.to_le_bytes(), &[])?;
    assert!(matches!(take(&edge, 3), Err(Astray::Cut(3))));

    // One more than the line names, and as many as there is no room for.
    for many in [2, 4] {
        let (near, far) = Plain::pair()?;
        send(&server, &4_u64.to_le_bytes(), &vec![far.as_fd(); many])?;
        drop(far);
        assert!(matches!(take(&edge, 4), Err(Astray::Cut(4))), "{many}");
        assert!(is_closed(&near)?, "{many}");
    }

    let (near, far) = Plain::pair()?;
    send(&server, &[5; 3], &[far.as_fd()])?;
    drop(far);
    assert!(matches!(take(&edge, 5), Err(Astray::NoNumber)));
    assert!(is_closed(&near)?);

    drop(server);
    assert!(matches!(take(&edge, 6), Err(Astray::Gone)));
    Ok(())
}

/// The limit is that of the whole process, so this runs in one of its own.
#[tokio::test]
async fn with_no_descriptor_free_none_is_taken() -> Tested {
    const ALONE: &str = "PHUX_TEST_NO_DESCRIPTOR_FREE";
    if std::env::var_os(ALONE).is_none() {
        let own = "process::tests::hands::with_no_descriptor_free_none_is_taken";
        let mut alone = std::process::Command::new(std::env::current_exe()?);
        let output = alone.args(["--exact", own]).env(ALONE, "1").output()?;
        assert!(output.status.success(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        return Ok(());
    }
    let (server, edge) = UnixStream::pair()?;
    let (near, far) = Plain::pair()?;
    give(&server, 1, far.as_fd()).await?;
    drop(far);
    let limit = getrlimit(Resource::Nofile);
    // The lowest number that is free is the first that can't be had.
    let free = rustix::io::dup(&near)?;
    let none = Rlimit {
        current: Some(u64::try_from(std::os::fd::AsRawFd::as_raw_fd(&free))?),
        maximum: limit.maximum,
    };
    drop(free);
    setrlimit(Resource::Nofile, none)?;
    let took = take(&edge, 1);
    setrlimit(Resource::Nofile, limit)?;
    assert!(matches!(took, Err(Astray::Cut(1))), "{took:?}");
    assert!(is_closed(&near)?);
    Ok(())
}

/// What `line` is heard as, where descriptor 1 came before it.
async fn heard(line: &str) -> Tested<(Result<Heard, Deaf>, Lines, Ends)> {
    let (mut words, edge_words) = UnixStream::pair()?;
    let (hands, edge_hands) = UnixStream::pair()?;
    let (near, far) = Plain::pair()?;
    give(&hands, 1, far.as_fd()).await?;
    words.write_all(line.as_bytes()).await?;
    let mut lines = Lines::new(edge_words.into_split().0);
    let heard = lines.next(&edge_hands).await;
    let ends = Ends {
        words,
        hands,
        edge_hands,
        near,
        far: far.into(),
    };
    Ok((heard, lines, ends))
}

struct Ends {
    words: UnixStream,
    hands: UnixStream,
    edge_hands: UnixStream,
    near: Plain,
    far: OwnedFd,
}

#[tokio::test]
async fn a_line_that_is_refused_takes_its_descriptor_with_it() -> Tested {
    let (refused, mut lines, mut ends) = heard("{\"carry\":1,\"fd\":1}\n").await?;
    assert!(matches!(refused, Ok(Heard::Refused(_))), "{refused:?}");
    drop(ends.far);
    assert!(is_closed(&ends.near)?);

    // The next line gets its own.
    let (mut near, far) = Plain::pair()?;
    give(&ends.hands, 2, far.as_fd()).await?;
    let line = "{\"carry\":2,\"fd\":2}\n{\"hold\":true}\n";
    ends.words.write_all(line.as_bytes()).await?;
    let refused = lines.next(&ends.edge_hands).await;
    assert!(matches!(refused, Ok(Heard::Refused(_))), "{refused:?}");
    let hold = lines.next(&ends.edge_hands).await?;
    assert!(matches!(
        hold,
        Heard::Word(ToEdge::Hold { hold: true }, None)
    ));
    near.write_all(b"still here")?;
    drop(far);
    Ok(())
}

#[tokio::test]
async fn a_line_that_cant_be_read_is_the_end() -> Tested {
    for line in [
        "what\n",
        "{\"what\":1}\n",
        "{\"hold\":true,\"more\":1}\n",
        "{\"hold\":null}\n",
        "{\"watch\":true,\"fd\":-1}\n",
    ] {
        let (heard, ..) = heard(line).await?;
        assert!(matches!(heard, Err(Deaf::Unread(_))), "{line}: {heard:?}");
    }
    let (heard, ..) = heard("{\"carry\":2,\"fd\":2}\n").await?;
    assert!(matches!(heard, Err(Deaf::Astray(_))), "{heard:?}");
    Ok(())
}
