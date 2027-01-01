//! A program at the creators' door of a server, line by line.

use std::io::{Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Instant;

use serde_json::Value;

use crate::server::{SOON, until};

pub struct Door {
    pub stream: UnixStream,
    pending: Vec<u8>,
}

impl Door {
    pub fn open(socket: &Path) -> Self {
        let stream = until("a server", || UnixStream::connect(socket).ok());
        stream.set_read_timeout(Some(SOON)).unwrap();
        stream.set_write_timeout(Some(SOON)).unwrap();
        Self {
            stream,
            pending: Vec::new(),
        }
    }

    pub fn send_bytes(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.stream.write_all(bytes)
    }

    pub fn send_line(&mut self, line: &str) {
        // At once: a server that refuses at the first byte does not read on.
        self.send_bytes(format!("{line}\n").as_bytes()).unwrap();
    }

    pub fn read_line(&mut self) -> std::io::Result<Vec<u8>> {
        loop {
            if let Some(end) = self.pending.iter().position(|byte| *byte == b'\n') {
                let line: Vec<_> = self.pending.drain(..=end).collect();
                return Ok(line);
            }
            let mut buf = [0; 8192];
            let n = self.stream.read(&mut buf)?;
            if n == 0 {
                return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof));
            }
            self.pending.extend_from_slice(&buf[..n]);
        }
    }

    pub fn message(&mut self) -> Value {
        let line = self.read_line().expect("a line");
        let line = String::from_utf8_lossy(&line);
        serde_json::from_str(line.trim_end()).unwrap_or_else(|error| panic!("{error}: {line}"))
    }

    pub fn until_type(&mut self, what: &str) -> Value {
        let end = Instant::now() + SOON;
        loop {
            assert!(Instant::now() < end, "never heard {what}");
            let message = self.message();
            if message["type"] == what {
                return message;
            }
        }
    }

    /// Nothing complete has arrived. Call it after other work, not as a wait.
    pub fn is_quiet(&mut self) -> bool {
        if self.pending.contains(&b'\n') {
            return false;
        }
        self.stream.set_nonblocking(true).unwrap();
        let mut buf = [0; 64];
        let read = self.stream.read(&mut buf);
        self.stream.set_nonblocking(false).unwrap();
        self.stream.set_read_timeout(Some(SOON)).unwrap();
        match read {
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => true,
            Ok(0) => false,
            Ok(n) => {
                self.pending.extend_from_slice(&buf[..n]);
                !self.pending.contains(&b'\n')
            }
            Err(error) => panic!("{error}"),
        }
    }
}
