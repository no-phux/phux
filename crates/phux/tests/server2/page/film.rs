//! `examples/film`: a program of another language that knows only
//! `docs/creators.md`, with a video.

use std::path::Path;
use std::process::{Child, Command, Stdio};

use phux_client_core::blocks::Activity;
use phux_core::block::{BlockKey, Open};
use phux_protocol::input::key::{ModSet, PhysicalKey};
use serde_json::json;

use super::{call, key, look, measure, picture_of, pixels, read};
use crate::cli::phux;
use crate::client::{Client, same};
use crate::creators::named;
use crate::server::{Server, built};

struct Film(Child);

impl Drop for Film {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn plays(server: &Server, film: &Path) -> Film {
    let program = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap())
        .join("../../examples/film/film.ts");
    let mut command = Command::new(built("phux"));
    command
        .env_clear()
        .env("HOME", server.home.path())
        .env("PATH", std::env::var_os("PATH").unwrap())
        .arg("--socket")
        .arg(server.socket())
        .args(["creator", "run", "--", "bun"])
        .arg(program)
        .arg(film)
        .stdin(Stdio::null());
    Film(command.spawn().unwrap())
}

/// Shown in the size it is asked in, stopped with Space, and where it was after
/// an upgrade.
#[test]
#[ignore = "needs bun and ffmpeg"]
fn a_video_is_a_tile_like_any_other() {
    let server = Server::new();
    let film = server.home.path().join("film.mkv");
    let made = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-f", "lavfi", "-i"])
        .args(["testsrc2=size=640x360:rate=30:duration=60", "-c:v", "mjpeg"])
        .arg(&film)
        .status()
        .unwrap();
    assert!(made.success());
    let mut client = Client::new(&server.socket());
    // Nobody asked for it, so it lies where such blocks do.
    let intake = same(&client.host_view().intake);
    client.watch(intake);
    let _film = plays(&server, &film);
    client.until("it is offered", |client| {
        named(client, "film.mkv").is_some()
    });
    let block = named(&client, "film.mkv").unwrap().key;
    let view = look(&mut client, block, "image/jpeg", pixels(320, 180, 100));
    picture_of(&mut client, view, (320, 180));
    call(&mut client, block, "seek", &json!({"seconds": 30})).unwrap();
    key(
        &mut client,
        view,
        PhysicalKey::Space,
        ModSet::empty(),
        Some(" "),
    );
    does(&mut client, block, Activity::Idle);
    let stands = read(&mut client, block, "look");
    assert_eq!(measure(&stands), Some((320, 180)));

    assert_eq!(phux(&server, &["upgrade", "--json"]).code, Some(0));
    let mut client = Client::new(&server.socket());
    client.watch(intake);
    client.until("its program is back", |client| {
        let live = client.mirror.view().and_then(|view| view.live_of(block));
        live.is_some_and(|live| live.down.is_none())
    });
    let view = look(&mut client, block, "image/jpeg", pixels(320, 180, 100));
    picture_of(&mut client, view, (320, 180));
    assert!(
        read(&mut client, block, "look") == stands,
        "it stands there"
    );
    key(
        &mut client,
        view,
        PhysicalKey::Space,
        ModSet::empty(),
        Some(" "),
    );
    does(&mut client, block, Activity::Working);
}

fn does(client: &mut Client, block: BlockKey, activity: Activity) {
    client.until("what it does", |client| {
        let live = client.mirror.view().and_then(|view| view.live_of(block));
        let status = live.and_then(|live| live.status.as_ref());
        status.is_some_and(|status| status.activity == Open::Known(activity))
    });
}
