//! Non-reaping exit observation on native action hosts (Linux and macOS).
//! WNOWAIT retains the zombie/PID reservation until the sole owner disarms its
//! process-group witness and performs the final Tokio wait.
use nix::libc;
use std::io;
use std::os::unix::process::ExitStatusExt as _;
use std::process::ExitStatus;
use std::time::Duration;

pub(super) async fn wait(pid: u32) -> io::Result<ExitStatus> {
    loop {
        match peek(pid) {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => tokio::time::sleep(Duration::from_millis(10)).await,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                tokio::task::yield_now().await;
            }
            Err(error) => return Err(error),
        }
    }
}

pub(super) fn peek(pid: u32) -> io::Result<Option<ExitStatus>> {
    // SAFETY: a zero siginfo_t is valid storage for waitid's output, including
    // the WNOHANG/no-status case where some kernels leave it untouched.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    // SAFETY: pid comes from the exclusively owned Child; info points to valid
    // writable storage. WNOWAIT observes but cannot reap/release that identity.
    let result = unsafe {
        libc::waitid(
            libc::P_PID,
            pid,
            &raw mut info,
            libc::WEXITED | libc::WNOWAIT | libc::WNOHANG,
        )
    };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    decode(pid, &info)
}

fn decode(pid: u32, info: &libc::siginfo_t) -> io::Result<Option<ExitStatus>> {
    // SAFETY: waitid succeeded; zero initialization covers its no-status case.
    let observed = unsafe { info.si_pid() };
    if observed == 0 {
        return Ok(None);
    }
    if u32::try_from(observed).ok() != Some(pid) || info.si_signo != libc::SIGCHLD {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unexpected native child identity",
        ));
    }
    // SAFETY: this is the SIGCHLD status for the selected owned child.
    let status = unsafe { info.si_status() };
    // Both supported native hosts use the POSIX wait-status byte layout.
    let raw = match info.si_code {
        libc::CLD_EXITED => status << 8,
        libc::CLD_KILLED => status,
        libc::CLD_DUMPED => status | 0x80,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected native child exit state",
            ));
        }
    };
    Ok(Some(ExitStatus::from_raw(raw)))
}
