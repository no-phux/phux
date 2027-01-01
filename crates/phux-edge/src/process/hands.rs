//! Hands a connection from one process to the other.
//!
//! Each descriptor comes with its number in 8 bytes, little endian, and before
//! the line that is about it. That names the same number, so a descriptor that went astray is never
//! taken for somebody else's. After anything that is not as it has to be, no
//! descriptor here can be trusted to be the one that was meant.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::time::Duration;

use rustix::cmsg_space;
use rustix::io::Errno;
use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};
use thiserror::Error;
use tokio::io::Interest;
use tokio::net::UnixStream;
use tokio::sync::Notify;
use tokio::time::Instant;

/// Why nothing that is handed over can be believed any more.
#[derive(Debug, Error)]
pub enum Astray {
    /// The other process is gone.
    #[error("the other process is gone")]
    Gone,
    /// There is none for the line that names this one.
    #[error("descriptor {0} did not come")]
    Missing(u64),
    /// It is not the one that the line named.
    #[error("descriptor {came} came in the place of {named}")]
    Another {
        /// The number in the line.
        named: u64,
        /// The number that came.
        came: u64,
    },
    /// There was a number without a descriptor, or with more than one. So it
    /// is too when this process has no descriptor free.
    #[error("descriptor {0} did not come whole")]
    Cut(u64),
    /// It came without a whole number.
    #[error("a descriptor came without its number")]
    NoNumber,
    /// The socket failed.
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// How many copies are kept. Of a server that lives, all are taken within a few
/// turns of its loop.
pub const MOST_KEPT: usize = 64;
/// How long one is kept at most.
pub const KEPT_FOR: Duration = Duration::from_secs(10);

/// What is handed over, until the other process says that it has it.
///
/// macOS may close a socket that is open in nothing but a message on its way,
/// and whoever has the other end is then cut off. A process that says nothing
/// uses up no descriptors here: there are only so many, and none for long.
#[derive(Debug, Default)]
pub struct Kept {
    all: RefCell<VecDeque<(u64, Instant, OwnedFd)>>,
    more: Notify,
}

impl Kept {
    /// Keep a copy of `fd`, which is about to go as `number`.
    ///
    /// # Errors
    ///
    /// So many wait already, or there is no descriptor left. Then it must not go.
    pub fn keep(&self, number: u64, fd: &OwnedFd) -> io::Result<()> {
        let mut all = self.all.borrow_mut();
        if all.len() >= MOST_KEPT {
            return Err(io::Error::other("the server takes nobody now"));
        }
        all.push_back((number, Instant::now() + KEPT_FOR, fd.try_clone()?));
        self.more.notify_one();
        Ok(())
    }

    /// The other process has that one.
    pub fn took(&self, number: u64) {
        self.all.borrow_mut().retain(|(kept, ..)| *kept != number);
    }

    /// End each connection that nobody took for so long. Nobody can say any more
    /// whether it is still whole, and both its ends hear that it is over.
    pub async fn ages(&self) {
        loop {
            let first = self.all.borrow().front().map(|(_, until, _)| *until);
            let Some(until) = first else {
                self.more.notified().await;
                continue;
            };
            tokio::time::sleep_until(until).await;
            let mut all = self.all.borrow_mut();
            while let Some((_, _, fd)) = all.pop_front_if(|(_, until, _)| *until <= Instant::now())
            {
                let _ = rustix::net::shutdown(&fd, rustix::net::Shutdown::Both);
            }
        }
    }
}

/// Hand over `fd` as `number`. Waits for room.
///
/// # Errors
///
/// The other process is gone.
pub async fn give(hands: &UnixStream, number: u64, fd: BorrowedFd<'_>) -> Result<(), Astray> {
    let bytes = number.to_le_bytes();
    let sent = hands.async_io(Interest::WRITABLE, || {
        let fds = [fd];
        let mut space = [std::mem::MaybeUninit::uninit(); cmsg_space!(ScmRights(1))];
        let mut with = SendAncillaryBuffer::new(&mut space);
        if !with.push(SendAncillaryMessage::ScmRights(&fds)) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let bytes = [io::IoSlice::new(&bytes)];
        Ok(sendmsg(
            hands.as_fd(),
            &bytes,
            &mut with,
            SendFlags::empty(),
        )?)
    });
    if sent.await? == bytes.len() {
        Ok(())
    } else {
        Err(Astray::NoNumber)
    }
}

/// Take the descriptor that a line named `number`. It is there already, or it
/// does not come.
///
/// # Errors
///
/// It is not exactly that one. Whatever came is closed.
pub fn take(hands: &UnixStream, number: u64) -> Result<OwnedFd, Astray> {
    let (came, fd) = match receive(hands.as_fd()) {
        Ok(received) => received?,
        Err(Errno::AGAIN) => return Err(Astray::Missing(number)),
        Err(why) => return Err(io::Error::from(why).into()),
    };
    if came == number {
        Ok(fd)
    } else {
        Err(Astray::Another {
            named: number,
            came,
        })
    }
}

/// One message. What fails for good is in the inner result.
fn receive(hands: BorrowedFd<'_>) -> rustix::io::Result<Result<(u64, OwnedFd), Astray>> {
    let mut bytes = [0; 8];
    // Room for one more than there has to be, so that a second one is seen.
    let mut space = [std::mem::MaybeUninit::uninit(); cmsg_space!(ScmRights(2))];
    let mut with = RecvAncillaryBuffer::new(&mut space);
    let got = recvmsg(
        hands,
        &mut [io::IoSliceMut::new(&mut bytes)],
        &mut with,
        flags(),
    )?;
    let mut fds = with.drain().flat_map(|message| match message {
        RecvAncillaryMessage::ScmRights(fds) => fds.collect(),
        _ => Vec::new(),
    });
    let (first, second) = (fds.next(), fds.next());
    if got.bytes == 0 {
        return Ok(Err(Astray::Gone));
    }
    if got.bytes != bytes.len() {
        return Ok(Err(Astray::NoNumber));
    }
    let number = u64::from_le_bytes(bytes);
    Ok(match (first, second) {
        (Some(fd), None) if !got.flags.contains(ReturnFlags::CTRUNC) => {
            #[cfg(not(target_os = "linux"))]
            rustix::io::fcntl_setfd(&fd, rustix::io::FdFlags::CLOEXEC)?;
            Ok((number, fd))
        }
        _ => Err(Astray::Cut(number)),
    })
}

/// No program that is started meanwhile gets it.
#[cfg(target_os = "linux")]
const fn flags() -> RecvFlags {
    RecvFlags::CMSG_CLOEXEC.union(RecvFlags::DONTWAIT)
}

/// macOS can't say so here, and the one that takes it does right after.
#[cfg(not(target_os = "linux"))]
const fn flags() -> RecvFlags {
    RecvFlags::DONTWAIT
}
