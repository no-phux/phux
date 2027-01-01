//! The way to a paired computer as one end of a socket, for a client that
//! only speaks to sockets, as the Blood app does. What it says there is what
//! `phux host-pipe` says: one line first, empty once the server is reached,
//! or else `refused WHY` or `lost WHY`; then the frames.
use std::ffi::{c_char, c_void};
use std::io;
use std::os::fd::IntoRawFd;
use std::os::unix::net::UnixStream as Socket;
use std::time::Duration;

use bytes::Bytes;
use phux_client_runtime::connection::{AttemptTrace, Way, WayError};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

use super::ffi::{attempt, parse_configuration};
use super::identity::optional_signer;

const DIAL: Duration = Duration::from_secs(15);

/// Whether another try is of no use, and what to say. Never what the peer
/// said, nor an error that may have a credential in it.
fn why_it_ended(why: &WayError) -> (bool, &'static str) {
    match why {
        WayError::Refused(_) => (true, "The server refused this phone. Pair it again."),
        WayError::Nonsense(_) => (true, "The server sent an invalid frame."),
        WayError::Broke(_) => {
            let known = why.only_phux_is_silent();
            (false, known.unwrap_or("The connection failed."))
        }
    }
}

/// The line that says so.
fn no_way(why: &WayError) -> String {
    let (is_final, said) = why_it_ended(why);
    format!("{} {said}", if is_final { "refused" } else { "lost" })
}

/// The person is gone when their end is closed, also before anything is there.
async fn closed(near: &mut UnixStream) {
    // The client says nothing before the first line, so all else is its end.
    let _ = near.read(&mut [0; 1]).await;
}

/// The same once it has spoken. What it still says has nowhere to go.
async fn ended(near: &mut Way) {
    while let Ok(Some(_)) = near.next().await {}
}

/// How the frames ended.
#[derive(Debug)]
enum End {
    /// The server hung up on a client that had spoken, and never said a word.
    Unanswered,
    /// It refused this phone before it said a word. QUIC tells only then.
    Refused(WayError),
    Over,
}

/// The frames pass both ways until one side ends.
async fn relay(near: &mut Way, far: &mut Way) -> End {
    let (mut asked, mut answered) = (false, false);
    loop {
        let sent = tokio::select! {
            said = near.next() => {
                let Ok(Some(frame)) = said else { return End::Over };
                asked = true;
                far.queue(frame);
                far.flush().await
            }
            said = far.next() => match said {
                Ok(Some(frame)) => {
                    answered = true;
                    near.queue(frame);
                    if near.flush().await.is_err() { return End::Over }
                    Ok(())
                }
                Ok(None) => Err(WayError::Broke(io::ErrorKind::UnexpectedEof.into())),
                Err(why) => Err(why),
            },
        };
        match sent {
            Ok(()) => {}
            Err(WayError::Broke(_)) if asked && !answered => return End::Unanswered,
            Err(why @ WayError::Refused(_)) if !answered => return End::Refused(why),
            Err(_) => return End::Over,
        }
    }
}

/// `unheard` asks an unanswering server whether it is of 1.x: the refusal that got lost.
async fn run(
    mut near: UnixStream,
    dial: impl Future<Output = Result<Way, WayError>>,
    unheard: impl Future<Output = Option<Bytes>>,
) {
    let dialed = tokio::select! {
        biased;
        () = closed(&mut near) => return,
        dialed = dial => dialed,
    };
    let line = match &dialed {
        Ok(_) => String::new(),
        Err(why) => no_way(why),
    };
    let told = near.write_all(format!("{line}\n").as_bytes()).await;
    if let (Ok(()), Ok(mut far)) = (told, dialed) {
        // The end of the socket says that it is over. Why is not for the screen.
        let mut near = Way::unix(near);
        let refusal = match relay(&mut near, &mut far).await {
            End::Unanswered => {
                drop(far);
                tokio::select! {
                    refusal = unheard => refusal,
                    () = ended(&mut near) => None,
                }
            }
            // The app takes such a line in place of the first frame too.
            End::Refused(why) => Some(format!("{}\n", no_way(&why)).into()),
            End::Over => None,
        };
        if let Some(refusal) = refusal {
            near.queue(refusal);
            let _ = near.flush().await;
        }
    }
}

/// Our end. The dial goes on for as long as it is open.
fn begin(
    dial: impl Future<Output = Result<Way, WayError>> + Send + 'static,
    unheard: impl Future<Output = Option<Bytes>> + Send + 'static,
) -> io::Result<Socket> {
    let (ours, near) = Socket::pair()?;
    ours.set_nonblocking(true)?;
    near.set_nonblocking(true)?;
    std::thread::Builder::new()
        .name("blood-pipe".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            if let Ok(runtime) = runtime {
                runtime.block_on(async {
                    if let Ok(near) = UnixStream::from_std(near) {
                        run(near, dial, unheard).await;
                    }
                });
            }
        })?;
    Ok(ours)
}

/// See Bridge.h. The caller owns the descriptor and ends the way by closing it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn phux_blood_way_pipe(config: *const c_char, identity: *mut c_void) -> i32 {
    attempt(|| {
        // SAFETY: Bridge.h borrows both inputs until this returns.
        let config = unsafe { parse_configuration(config)? };
        let target = config.target_with_identity(unsafe { optional_signer(identity) })?;
        let old = target.clone();
        let dial = async move {
            // Blood opens a fresh pipe for each retry. Each pipe dials once.
            let trace = AttemptTrace::new(AttemptTrace::connection(), 1);
            trace.record("attempt_started");
            trace.scope(Way::dial(&target, DIAL)).await
        };
        let ours = begin(dial, async move { old.unheard_refusal().await })
            .map_err(|_| "Could not start the connection.")?;
        Ok(Some(ours.into_raw_fd()))
    })
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests;
