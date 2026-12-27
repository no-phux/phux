//! A file on its way to a computer, when the line breaks, the server has no
//! time or it is not taken.

use std::error::Error;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::cli::{Said, phux, phux_at, with};
use crate::server::{Server, built};

type Tested = Result<(), Box<dyn Error>>;

/// More than one piece, which is 1 MiB, and less than two.
const CARRIES: usize = 3 << 19;

/// What the server on `to` is reached through. No connection carries more than
/// [`CARRIES`] in one direction; with each that breaks, `breaks` is called.
/// How many did, it says.
fn a_bad_line(
    at: &Path,
    to: PathBuf,
    breaks: impl Fn() + Send + Sync + 'static,
) -> Result<Arc<AtomicUsize>, Box<dyn Error>> {
    let listens = UnixListener::bind(at)?;
    let (broken, breaks) = (Arc::new(AtomicUsize::new(0)), Arc::new(breaks));
    let counted = Arc::clone(&broken);
    std::thread::spawn(move || {
        for near in listens.incoming().map_while(Result::ok) {
            let Ok(far) = UnixStream::connect(&to) else {
                return;
            };
            for (from, to) in [(&near, &far), (&far, &near)] {
                let (Ok(from), Ok(to)) = (from.try_clone(), to.try_clone()) else {
                    return;
                };
                let (broken, breaks) = (Arc::clone(&broken), Arc::clone(&breaks));
                std::thread::spawn(move || {
                    if carry(&from, &to) {
                        breaks();
                        broken.fetch_add(1, Ordering::SeqCst);
                    }
                    let _ = from.shutdown(Shutdown::Both);
                    let _ = to.shutdown(Shutdown::Both);
                });
            }
        }
    });
    Ok(counted)
}

/// Whether it broke, and did not end by itself.
fn carry(mut from: &UnixStream, mut to: &UnixStream) -> bool {
    let (mut bytes, mut left) = (vec![0; 65536], CARRIES);
    while left > 0 {
        let Ok(count @ 1..) = from.read(&mut bytes) else {
            return false;
        };
        if to.write_all(&bytes[..count]).is_err() {
            return false;
        }
        left = left.saturating_sub(count);
    }
    true
}

/// A server that has this in its environment.
fn server_with(name: &str, value: &str) -> Result<Server, Box<dyn Error>> {
    let home = tempfile::tempdir()?;
    let program = home.path().join("server");
    let built = built("phux2-server");
    let script = format!(
        "#!/bin/sh\n{name}={value} exec '{}' \"$@\"\n",
        built.display()
    );
    std::fs::write(&program, script)?;
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700))?;
    Ok(Server::run_by(home, &program))
}

/// A file with so many bytes, no two pieces of which are the same.
fn file(server: &Server, long: usize) -> Result<PathBuf, Box<dyn Error>> {
    let path = server.home.path().join("long.txt");
    let lines = (0..).map(|line: usize| format!("{line:09}\n"));
    let bytes: Vec<u8> = lines.take(long / 10).flat_map(String::into_bytes).collect();
    std::fs::write(&path, bytes)?;
    Ok(path)
}

/// Copy it to the computer it is on, whose server answers on `socket`.
fn copy(server: &Server, socket: &Path, file: &Path) -> Result<Said, Box<dyn Error>> {
    let host = phux(server, &["whoami", "--json"]).json()["host"].clone();
    let to = format!("{}:", host.as_str().ok_or("no name")?);
    let file = file.to_str().ok_or("no text")?;
    Ok(phux_at(server.home.path(), socket, &["cp", file, &to]))
}

/// What the server keeps of all that came.
fn kept(server: &Server) -> Vec<String> {
    let files = std::fs::read_dir(server.home.path().join("uploads"));
    let files = files.into_iter().flatten().map_while(Result::ok);
    files
        .map(|file| file.file_name().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn a_copy_goes_on_where_the_line_broke() -> Tested {
    let server = Server::new();
    let file = file(&server, 7 << 19)?;
    let at = server.home.path().join("line/phux2.sock");
    std::fs::create_dir(at.parent().ok_or("no folder")?)?;
    let broken = a_bad_line(&at, server.socket(), || {})?;
    let said = copy(&server, &at, &file)?;
    said.ok();
    assert!(std::fs::read(said.out.trim())? == std::fs::read(&file)?);
    assert!(broken.load(Ordering::SeqCst) > 2);
    assert!(kept(&server).iter().all(|name| !name.contains(".part")));
    Ok(())
}

#[test]
fn a_server_without_time_is_asked_again() -> Tested {
    for verb in ["cp", "upload"] {
        let server = server_with("PHUX_TEST_PUT_EXHAUST", "3")?;
        let file = file(&server, 100)?;
        let said = if verb == "cp" {
            copy(&server, &server.socket(), &file)?
        } else {
            let at = with(&server, "work", &["cat"]);
            phux(&server, &["upload", &at, file.to_str().ok_or("no text")?])
        };
        said.ok();
        assert_eq!(std::fs::read(said.out.trim())?, std::fs::read(&file)?);
    }
    Ok(())
}

#[test]
fn a_copy_that_is_refused_leaves_nothing() -> Tested {
    let server = server_with("PHUX_UPLOAD_MAX_BYTES", "1500000")?;
    let file = file(&server, 3 << 20)?;
    let said = copy(&server, &server.socket(), &file)?;
    assert!(said.err.contains("quota"), "{said:?}");
    assert_ne!(said.code, Some(0));
    assert_eq!(kept(&server), [""; 0]);

    // More than any server takes.
    std::fs::File::create(&file)?.set_len(65 << 20)?;
    let said = copy(&server, &server.socket(), &file)?;
    assert!(said.err.contains("64 MiB"), "{said:?}");
    assert_ne!(said.code, Some(0));
    assert_eq!(kept(&server), [""; 0]);
    Ok(())
}

/// Part of it is there already.
#[test]
fn a_copy_of_what_becomes_shorter_leaves_nothing() -> Tested {
    let server = Server::new();
    let file = file(&server, 7 << 19)?;
    let at = server.home.path().join("line/phux2.sock");
    std::fs::create_dir(at.parent().ok_or("no folder")?)?;
    let cut = file.clone();
    let broken = a_bad_line(&at, server.socket(), move || {
        drop(std::fs::write(&cut, "short"));
    })?;
    let said = copy(&server, &at, &file)?;
    assert_eq!(said.code, Some(1), "{said:?}");
    assert!(said.err.contains("shorter"), "{said:?}");
    assert!(broken.load(Ordering::SeqCst) > 0);
    assert_eq!(kept(&server), [""; 0]);
    Ok(())
}
