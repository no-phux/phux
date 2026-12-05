//! A stopped Neovim cannot trap the daemon in a blocking pipe write. Input
//! admission is bounded separately; this deadline returns control to shutdown.
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

pub(super) struct Pipe<W> {
    inner: W,
    timeout: Duration,
    deadline: Option<Instant>,
}

impl<W: Write + AsRawFd> Pipe<W> {
    pub fn new(inner: W, timeout: Duration) -> io::Result<Self> {
        let fd = inner.as_raw_fd();
        // SAFETY: this exclusively owned live pipe/socket fd supports fcntl.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            inner,
            timeout,
            deadline: None,
        })
    }

    fn writable(&self, deadline: Instant) -> io::Result<()> {
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let mut poll = libc::pollfd {
                fd: self.inner.as_raw_fd(),
                events: libc::POLLOUT,
                revents: 0,
            };
            let millis = remaining.as_millis().clamp(1, i32::MAX as u128) as i32;
            // SAFETY: one initialized pollfd remains live for this bounded call.
            let ready = unsafe { libc::poll(&mut poll, 1, millis) };
            if ready > 0 {
                return Ok(());
            }
            if ready == 0 {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }
}

impl<W: Write + AsRawFd> Write for Pipe<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // BufWriter/write_all may call us repeatedly after SHORT successful
        // writes. One absolute deadline spans the whole burst until flush.
        let deadline = *self.deadline.get_or_insert(Instant::now() + self.timeout);
        loop {
            if Instant::now() >= deadline {
                return Err(io::ErrorKind::TimedOut.into());
            }
            match self.inner.write(bytes) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    self.writable(deadline)?
                }
                result => return result,
            }
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()?;
        self.deadline = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;
    struct Trickle(UnixStream);
    impl AsRawFd for Trickle {
        fn as_raw_fd(&self) -> std::os::fd::RawFd {
            self.0.as_raw_fd()
        }
    }
    impl Write for Trickle {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            std::thread::sleep(Duration::from_millis(2));
            Ok(bytes.len().min(1))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn positive_short_writes_cannot_extend_a_single_bursts_deadline() {
        let (socket, _peer) = UnixStream::pair().unwrap();
        let mut pipe = Pipe::new(Trickle(socket), Duration::from_millis(15)).unwrap();
        let began = Instant::now();
        let error = pipe.write_all(&[0; 64]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(began.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn completed_flush_restarts_the_deadline_for_a_later_rpc() {
        let (socket, _peer) = UnixStream::pair().unwrap();
        let mut pipe = Pipe::new(socket, Duration::from_millis(10)).unwrap();
        pipe.write_all(b"first").unwrap();
        pipe.flush().unwrap();
        std::thread::sleep(Duration::from_millis(20));
        pipe.write_all(b"later").unwrap();
    }

    #[test]
    fn an_unread_pipe_has_a_bounded_write_deadline() {
        let (socket, _unread) = UnixStream::pair().unwrap();
        let mut pipe = Pipe::new(socket, Duration::from_millis(20)).unwrap();
        let bytes = [0u8; 16384];
        let start = Instant::now();
        let error = loop {
            if let Err(error) = pipe.write(&bytes) {
                break error;
            }
        };
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(start.elapsed() < Duration::from_secs(1));
    }
}
