//! What the client says on its stderr. Its screen is still up while it says it,
//! so phux takes it and says it on the terminal that was put back. Of a crash it
//! says one line and keeps the rest.

use std::io::Write as _;
use std::process::ExitStatus;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt as _};

use super::ending_of;

/// The most that is kept, from the end.
const MOST: usize = 64 << 10;
/// How long the pipe of an ended client may stay open: a program that it left
/// behind may have it too.
const QUIET: Duration = Duration::from_secs(1);

/// The status of a client whose server did not come back. phux says that itself.
pub(super) const SERVER_GONE: i32 = 69;

/// The status of a client that found nothing open. It says so itself.
pub(super) const NOTHING_OPEN: i32 = 66;

/// What a client says while it runs.
pub(super) struct Words {
    task: tokio::task::JoinHandle<()>,
    said: Arc<Mutex<Vec<u8>>>,
}

impl Words {
    /// Reads all the time: a full pipe would stop the client.
    pub(super) fn hear(mut from: impl AsyncRead + Send + Unpin + 'static) -> Self {
        let said = Arc::new(Mutex::new(Vec::new()));
        let kept = said.clone();
        let task = tokio::spawn(async move {
            let mut bytes = vec![0; 8 << 10];
            while let Ok(count @ 1..) = from.read(&mut bytes).await {
                let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                kept.extend_from_slice(&bytes[..count]);
                let over = kept.len().saturating_sub(MOST);
                kept.drain(..over);
            }
        });
        Self { task, said }
    }

    async fn all(mut self) -> Vec<u8> {
        if tokio::time::timeout(QUIET, &mut self.task).await.is_err() {
            self.task.abort();
        }
        std::mem::take(&mut *self.said.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Once the client has ended and the terminal is back: passes on what it
    /// said, or keeps it if it crashed. Answers how it crashed, in a line.
    pub(super) async fn over(self, status: ExitStatus) -> Option<String> {
        let said = self.all().await;
        if status.code() == Some(SERVER_GONE) {
            return None;
        }
        if !crashed(status) {
            let _ = std::io::stderr().write_all(&said);
            return None;
        }
        let said = String::from_utf8_lossy(&said);
        let ended = ending_of(status);
        let version = phux_config::build_name::label();
        let kept = match crate::commands::report::keep_client_crash(&ended, version, &said) {
            Ok(path) => format!("the record is in {}", path.display()),
            Err(error) => format!("no record could be kept: {error}"),
        };
        let what = said
            .lines()
            .find(|line| line.starts_with("blood "))
            .map_or_else(String::new, |line| format!(": {}", line.trim_end()));
        Some(format!("it {ended}{what}; {kept}"))
    }
}

/// Status 101 is a trap. The signals that ask a program to end are no crash.
fn crashed(status: ExitStatus) -> bool {
    use std::os::unix::process::ExitStatusExt as _;
    status.code() == Some(101) || status.signal().is_some_and(|n| !matches!(n, 1 | 2 | 15))
}

#[cfg(test)]
mod tests {
    use super::{MOST, Words, crashed};

    type Outcome = Result<(), Box<dyn std::error::Error>>;

    async fn client(script: &str) -> std::io::Result<(std::process::ExitStatus, Words)> {
        let mut client = tokio::process::Command::new("/bin/sh")
            .args(["-c", script])
            .stderr(std::process::Stdio::piped())
            .spawn()?;
        let pipe = client.stderr.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
        let words = Words::hear(pipe);
        Ok((client.wait().await?, words))
    }

    #[tokio::test]
    async fn a_client_that_says_a_lot_is_not_stopped_and_the_end_is_kept() -> Outcome {
        let script = "head -c 1000000 /dev/zero | tr '\\0' a >&2; echo end >&2; exit 101";
        let (status, words) = client(script).await?;
        assert!(crashed(status));
        let said = words.all().await;
        assert_eq!(said.len(), MOST);
        assert!(said.ends_with(b"aend\n"));
        Ok(())
    }

    #[tokio::test]
    async fn a_signal_is_a_crash_unless_it_asks_to_end() -> Outcome {
        for (signal, crash) in [
            ("SEGV", true),
            ("KILL", true),
            ("TERM", false),
            ("HUP", false),
        ] {
            let (status, _) = client(&format!("kill -{signal} $$")).await?;
            assert_eq!(crashed(status), crash, "{signal}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_program_the_client_left_behind_is_not_waited_for() -> Outcome {
        let (_, words) = client("sleep 20 & echo bye >&2").await?;
        let began = std::time::Instant::now();
        assert_eq!(words.all().await, b"bye\n");
        assert!(began.elapsed() < std::time::Duration::from_secs(10));
        Ok(())
    }
}
