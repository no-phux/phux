//! A socket that is the server of another computer. Each connection to it
//! gets a `phux host-pipe` of its own.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader};
use tokio::net::{UnixListener, UnixStream};

/// The socket, and the folder it is in, which goes when it is dropped.
pub(super) fn door(host: &str) -> Result<(PathBuf, tempfile::TempDir), String> {
    let said = |why: std::io::Error| format!("a socket for {host}: {why}");
    let dir = tempfile::Builder::new()
        .prefix("phux-lua-")
        .tempdir()
        .map_err(said)?;
    let door = dir.path().join("s");
    let near = std::os::unix::net::UnixListener::bind(&door).map_err(said)?;
    near.set_nonblocking(true).map_err(said)?;
    let (host, inside) = (host.to_owned(), dir.path().to_owned());
    std::thread::Builder::new()
        .name("phux-lua-far".to_owned())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(serve(near, &inside, &host))
        })
        .map_err(said)?;
    Ok((door, dir))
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
