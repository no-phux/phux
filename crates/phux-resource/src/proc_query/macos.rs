//! What macOS says of the arguments and variables of a process.

use std::ptr;

/// `sysctl(KERN_PROCARGS2)`: `[argc: i32][exec_path\0][padding]
/// [argv...\0][env...]`; read exactly `argc` strings, else `None`.
pub(super) fn process_argv(pid: i32) -> Option<Vec<String>> {
    let buf = procargs2(pid)?;
    parse_procargs2(&buf).map(|(argv, _)| argv)
}

/// The environment that follows argv in the same blob, up to the first
/// empty string.
pub(super) fn process_env(pid: i32, names: &[&str]) -> Option<Vec<(String, String)>> {
    with_env(pid, |entries| super::pick_env(entries, names))
}

pub(super) fn env_is_untold(pid: i32) -> bool {
    !with_env(pid, |entries| super::has_env(entries)).unwrap_or_default()
}

fn with_env<T>(pid: i32, read: impl FnOnce(&mut dyn Iterator<Item = &[u8]>) -> T) -> Option<T> {
    let buf = procargs2(pid)?;
    let (_, env_start) = parse_procargs2(&buf)?;
    let mut entries = buf
        .get(env_start..)?
        .split(|b| *b == 0)
        .take_while(|entry| !entry.is_empty());
    Some(read(&mut entries))
}

/// Fetch the raw `KERN_PROCARGS2` blob for `pid`.
fn procargs2(pid: i32) -> Option<Vec<u8>> {
    let mut mib: [libc::c_int; 3] = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size: libc::size_t = 0;

    // SAFETY: `mib` has 3 ints matching `namelen`; NULL `oldp` is the
    // size query, so the kernel writes only `size`.
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            ptr::null_mut(),
            ptr::addr_of_mut!(size),
            ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || size == 0 {
        return None;
    }

    let mut buf = vec![0u8; size];
    // SAFETY: `buf` is an owned `size`-byte allocation and `size` is
    // passed as `oldlenp`, so the kernel writes at most `size` bytes.
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buf.as_mut_ptr().cast::<libc::c_void>(),
            ptr::addr_of_mut!(size),
            ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return None;
    }
    buf.truncate(size);
    Some(buf)
}

/// Pure parser for the `KERN_PROCARGS2` layout: argv, and the offset
/// in `buf` where the environment starts.
fn parse_procargs2(buf: &[u8]) -> Option<(Vec<String>, usize)> {
    const ARGC_LEN: usize = 4;
    let argc_bytes: [u8; ARGC_LEN] = buf.get(..ARGC_LEN)?.try_into().ok()?;
    let argc = usize::try_from(i32::from_ne_bytes(argc_bytes)).ok()?;
    if argc == 0 {
        return None;
    }

    let rest = buf.get(ARGC_LEN..)?;
    // Skip the exec path (NUL-terminated) ...
    let exec_end = rest.iter().position(|b| *b == 0)?;
    let mut cursor = exec_end + 1;
    // ... and the NUL padding the kernel inserts to realign argv.
    while rest.get(cursor) == Some(&0) {
        cursor += 1;
    }

    let mut argv = Vec::with_capacity(argc);
    for _ in 0..argc {
        let tail = rest.get(cursor..)?;
        let end = tail.iter().position(|b| *b == 0).unwrap_or(tail.len());
        argv.push(String::from_utf8_lossy(&tail[..end]).into_owned());
        cursor += end + 1;
    }
    Some((argv, ARGC_LEN + cursor))
}

#[cfg(test)]
mod tests {
    use super::parse_procargs2;

    #[test]
    fn the_environment_starts_after_argv() {
        let raw = blob(1, "/bin/x", 2, &["x"]);
        let (_, env_start) = parse_procargs2(&raw).expect("parses");
        assert_eq!(&raw[env_start..], b"PATH=/usr/bin\0");
    }

    fn blob(argc: i32, exec_path: &str, pad: usize, argv: &[&str]) -> Vec<u8> {
        let mut out = argc.to_ne_bytes().to_vec();
        out.extend_from_slice(exec_path.as_bytes());
        out.push(0);
        out.extend(std::iter::repeat_n(0u8, pad));
        for arg in argv {
            out.extend_from_slice(arg.as_bytes());
            out.push(0);
        }
        out.extend_from_slice(b"PATH=/usr/bin\0");
        out
    }

    #[test]
    fn parses_argv_past_exec_path_and_padding() {
        let raw = blob(2, "/usr/local/bin/node", 6, &["node", "/opt/cli.js"]);
        let (argv, _) = parse_procargs2(&raw).expect("parses");
        assert_eq!(argv, vec!["node".to_owned(), "/opt/cli.js".to_owned()]);
    }

    #[test]
    fn truncated_and_degenerate_blobs_are_none() {
        assert!(parse_procargs2(&[]).is_none());
        assert!(parse_procargs2(&[1, 2]).is_none());
        assert!(parse_procargs2(&0i32.to_ne_bytes()).is_none(), "argc 0");
        // argc claims 3 args but the blob holds none.
        let mut raw = 3i32.to_ne_bytes().to_vec();
        raw.extend_from_slice(b"/bin/x\0");
        assert!(parse_procargs2(&raw).is_none());
    }
}
