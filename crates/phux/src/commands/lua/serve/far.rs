//! A socket that is the server of another computer. Each connection to it
//! gets a `phux host-pipe` of its own.

use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use phux_config::socket::{LINE_TWO_SOCKET, temp_dir_for_socket};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader};
use tokio::net::{UnixListener, UnixStream};

const NAME: &str = "phux-lua-";

/// A folder only this user can look into. It goes with this.
pub(super) struct Door {
    dir: PathBuf,
}

impl Door {
    fn new() -> std::io::Result<Self> {
        let own = PathBuf::from(format!("{NAME}{}", uuid::Uuid::new_v4().simple()));
        let all = temp_dir_for_socket(&own.join(LINE_TWO_SOCKET));
        sweep(&all);
        let dir = all.join(own);
        // Fails on one that exists, so nobody can have prepared it.
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
        Ok(Self { dir })
    }

    pub(super) fn socket(&self) -> PathBuf {
        self.dir.join(LINE_TWO_SOCKET)
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Takes away the folders of those that were killed: nobody listens there.
fn sweep(all: &Path) {
    let Ok(entries) = std::fs::read_dir(all) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().starts_with(NAME) {
            continue;
        }
        if refuses(&entry.path().join(LINE_TWO_SOCKET)) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

fn refuses(socket: &Path) -> bool {
    std::os::unix::net::UnixStream::connect(socket)
        .is_err_and(|why| why.kind() == std::io::ErrorKind::ConnectionRefused)
}

/// A way to the server of `host`.
pub(super) fn door(host: &str) -> std::io::Result<Door> {
    let door = Door::new()?;
    let near = std::os::unix::net::UnixListener::bind(door.socket())?;
    near.set_nonblocking(true)?;
    let (host, inside) = (host.to_owned(), door.dir.clone());
    std::thread::Builder::new()
        .name("phux-lua-far".to_owned())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(serve(near, &inside, &host))
        })?;
    Ok(door)
}

async fn serve(
    near: std::os::unix::net::UnixListener,
    dir: &Path,
    host: &str,
) -> std::io::Result<()> {
    let near = UnixListener::from_std(near)?;
    for n in 0_u64.. {
        let (client, _) = near.accept().await?;
        let (path, host) = (dir.join(n.to_string()), host.to_owned());
        let far = UnixListener::bind(&path)?;
        tokio::spawn(async move {
            if let Err(why) = carry(client, &far, &path, &host).await {
                tracing::warn!(%why, %host, "lua serve did not reach the server");
            }
            let _ = std::fs::remove_file(&path);
        });
    }
    Ok(())
}

/// Closing `client` tells the Lua that the server is not there.
async fn carry(
    client: UnixStream,
    far: &UnixListener,
    path: &Path,
    host: &str,
) -> std::io::Result<()> {
    let mut pipe = tokio::process::Command::new(std::env::current_exe()?)
        .args(["host-pipe", "--", host])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let server = tokio::select! {
        server = far.accept() => server?.0,
        ended = pipe.wait() => return Err(std::io::Error::other(format!("host-pipe ended: {}", ended?))),
    };
    let (server, mut to_server) = server.into_split();
    let mut server = BufReader::new(server);
    // It says first whether it got there.
    let mut why = String::new();
    (&mut server).take(4096).read_line(&mut why).await?;
    if why != "\n" {
        return Err(std::io::Error::other(why));
    }
    let (mut client, mut to_client) = client.into_split();
    tokio::select! {
        end = tokio::io::copy(&mut client, &mut to_server) => end,
        end = tokio::io::copy_buf(&mut server, &mut to_client) => end,
    }
    .map(drop)
}
