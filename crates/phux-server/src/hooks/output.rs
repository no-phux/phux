//! Drain both pipes independently; retain only a bounded diagnostic tail.
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use tokio::io::{AsyncRead, AsyncReadExt as _};

pub(super) const LIMIT: usize = 64 * 1024;

pub(super) struct Capture {
    task: tokio::task::JoinHandle<()>,
    tail: Arc<Mutex<VecDeque<u8>>>,
}

impl Capture {
    pub(super) fn start<R: AsyncRead + Unpin + 'static>(pipe: Option<R>) -> Self {
        let tail = Arc::new(Mutex::new(VecDeque::new()));
        let captured = Arc::clone(&tail);
        let task = tokio::task::spawn_local(async move { drain(pipe, captured).await });
        Self { task, tail }
    }

    pub(super) async fn finish(mut self) -> String {
        let _ = tokio::time::timeout(Duration::from_millis(100), &mut self.task).await;
        // A deliberately escaped daemon can hold a pipe open after the owned
        // group has died. Keep all captured data even when draining times out.
        self.task.abort();
        let bytes: Vec<_> = self
            .tail
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .copied()
            .collect();
        let text = String::from_utf8_lossy(&bytes);
        let mut start = text.len().saturating_sub(LIMIT);
        while !text.is_char_boundary(start) {
            start += 1;
        }
        text[start..].to_owned()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn drain<R: AsyncRead + Unpin>(pipe: Option<R>, tail: Arc<Mutex<VecDeque<u8>>>) {
    let Some(mut pipe) = pipe else {
        return;
    };
    let mut chunk = [0; 8192];
    loop {
        let count = match pipe.read(&mut chunk).await {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let mut tail = tail.lock().unwrap_or_else(PoisonError::into_inner);
        tail.extend(&chunk[..count]);
        let excess = tail.len().saturating_sub(LIMIT);
        tail.drain(..excess);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt as _;

    #[test]
    fn timeout_keeps_already_captured_diagnostics() {
        crate::test_support::block_on_local(async {
            let (mut writer, reader) = tokio::io::duplex(1024);
            let capture = Capture::start(Some(reader));
            writer
                .write_all(b"diagnostic before a stalled pipe")
                .await
                .unwrap();
            assert_eq!(capture.finish().await, "diagnostic before a stalled pipe");
            drop(writer);
        });
    }

    #[test]
    fn invalid_utf8_still_has_a_bounded_tail() {
        crate::test_support::block_on_local(async {
            let (mut writer, reader) = tokio::io::duplex(1024);
            let capture = Capture::start(Some(reader));
            let writing = tokio::task::spawn_local(async move {
                writer.write_all(&vec![0xff; LIMIT * 2]).await.unwrap();
                writer.write_all(b"final context").await.unwrap();
            });
            writing.await.unwrap();
            let output = capture.finish().await;
            assert!(output.len() <= LIMIT);
            assert!(output.ends_with("final context"));
        });
    }
}
