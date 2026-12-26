//! `phux rec` on a 2.0 server.

use std::path::PathBuf;
use std::process::{Child, Stdio};

use phux_record::Replayer;
use phux_record::cast::{CastEvent, CastHeader, EventCode, read_cast};
use serde_json::Value;

use crate::cli::{phux, phux_command, shows, with};
use crate::client::{Client, same};
use crate::server::{Server, tell, until};

/// A `phux rec` that runs.
struct Recorder {
    child: Child,
    file: PathBuf,
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Recorder {
    /// Start one, and wait until it has its first picture.
    fn new(server: &Server, args: &[&str]) -> Self {
        let home = server.home.path();
        let mut command = phux_command(home, &server.socket());
        let command = command.args(["rec", "--json", "-o", "work.cast"]);
        let child = command.args(args).stdout(Stdio::piped()).spawn().unwrap();
        until("it records", || {
            (phux(server, &["rec", "mark", "begins"]).code == Some(0)).then_some(())
        });
        let file = home.join("work.cast");
        Self { child, file }
    }

    /// What it recorded, and said, once it is done.
    fn ends(&mut self) -> (CastHeader, Vec<CastEvent>, Value) {
        let status = until("it is done", || self.child.try_wait().unwrap());
        assert!(status.success());
        let said = serde_json::from_reader(self.child.stdout.take().unwrap()).unwrap();
        let file = std::fs::File::open(&self.file).unwrap();
        let (header, events) = read_cast(std::io::BufReader::new(file)).unwrap();
        (header, events, said)
    }
}

/// The lines on the screen after all of it was played.
fn played(header: &CastHeader, events: &[CastEvent]) -> Vec<String> {
    let mut screen = Replayer::new(header.cols, header.rows).unwrap();
    for event in events {
        match event.code {
            EventCode::Output => screen.feed(event.data.as_bytes()),
            EventCode::Resize => {
                let (cols, rows) = event.data.split_once('x').unwrap();
                screen
                    .resize(cols.parse().unwrap(), rows.parse().unwrap())
                    .unwrap();
            }
            _ => {}
        }
    }
    let frame = screen.sample().unwrap().unwrap().frame;
    let rows = frame.cells.chunks(usize::from(frame.cols));
    let text = |row: &[phux_core::screen::RenderedCell]| -> String {
        row.iter().map(|cell| cell.grapheme.as_str()).collect()
    };
    rows.map(|row| text(row).trim_end().to_owned()).collect()
}

/// The same of the block itself.
fn on_screen(server: &Server, at: &str) -> Vec<String> {
    let screen = phux(server, &["snapshot", "--json", at]).json();
    let lines = screen["lines"].as_array().unwrap().iter();
    lines
        .map(|line| line.as_str().unwrap().trim_end().to_owned())
        .collect()
}

fn of(events: &[CastEvent], code: EventCode) -> Vec<&str> {
    let events = events.iter().filter(|event| event.code == code);
    events.map(|event| event.data.as_str()).collect()
}

/// A new size makes a new picture, and the recording goes on from that one.
#[test]
fn a_recording_goes_across_a_resize_to_the_end() {
    let server = Server::new();
    phux(&server, &["new", "--json", "--empty", "-s", "work"]).json();
    let program = "seq 1 200; read a; echo got $a; read b; echo then $b; exit 3";
    let args = ["spawn", "--retain", "--session", "work", "--"];
    let made = phux(&server, &[&args[..], &["/bin/sh", "-c", program]].concat());
    let at = made.out.trim().to_owned();
    shows(&server, &at, "200");
    let mut recorder = Recorder::new(&server, &[&at]);
    let types = |text: &str| {
        let typed = phux(&server, &["send-keys", &at, text, "Enter"]);
        assert_eq!(typed.code, Some(0), "{typed:?}");
    };
    types("one");
    shows(&server, &at, "got one");

    let mut person = Client::new(&server.socket());
    let host = person.host_view();
    let work = host.sessions.iter().find(|line| line.blocks > 0).unwrap();
    person.watch(same(&work.session.key));
    let block = person.mirror.view().unwrap().blocks().next().unwrap().key;
    person.open_view(block, Some((60, 12)));
    until("it has that size", || {
        let screen = phux(&server, &["snapshot", "--json", &at]).json();
        (screen["cols"] == 60 && screen["rows"] == 12).then_some(())
    });
    types("two");

    let (header, events, said) = recorder.ends();
    assert_eq!(of(&events, EventCode::Exit), ["3"]);
    assert_eq!(events.last().unwrap().code, EventCode::Exit);
    assert_eq!(of(&events, EventCode::Resize).last(), Some(&"60x12"));
    // The picture of the new size may come only after the last words.
    let again = events.windows(2).find(|two| {
        two[1].code == EventCode::Output
            && two[1].data.contains("\n200\r")
            && two[0].code != EventCode::Resize
    });
    assert!(again.is_none(), "a picture of the same size: {again:?}");
    assert_eq!(said["format"], "cast", "{said}");
    let first = &events[0].data;
    assert!(
        first.contains("\n200\r") && !first.contains("\n100\r"),
        "{first:?}"
    );
    assert_eq!(played(&header, &events), on_screen(&server, &at));
}

/// The server drops what a slow client did not take, and gives it a new
/// picture instead.
#[test]
fn a_slow_recording_is_right_at_its_end() {
    let server = Server::new();
    phux(&server, &["new", "--json", "--empty", "-s", "work"]).json();
    let program = "read a; seq -f %079.0f 1 100000; echo over";
    let args = ["spawn", "--retain", "--session", "work", "--"];
    let made = phux(&server, &[&args[..], &["/bin/sh", "-c", program]].concat());
    let at = made.out.trim().to_owned();
    let mut recorder = Recorder::new(&server, &[&at]);
    tell(&recorder.child, libc::SIGSTOP);
    phux(&server, &["send-keys", &at, "Enter"]);
    shows(&server, &at, "over");
    tell(&recorder.child, libc::SIGCONT);
    let (header, events, _) = recorder.ends();
    let output = of(&events, EventCode::Output).concat();
    assert!(!output.contains("0050000\r"), "nothing was left out");
    assert_eq!(played(&header, &events), on_screen(&server, &at));
}

/// Marks and Ctrl-C, for a session as a client draws it.
#[test]
fn a_session_is_recorded_as_a_client_draws_it() {
    let server = Server::new();
    let left = with(&server, "work", &["sh", "-c", "echo left; exec cat"]);
    let args = [
        "spawn", "--json", "--target", &left, "--split", "vertical", "--",
    ];
    let beside = ["sh", "-c", "echo beside; exec cat"];
    phux(&server, &[&args[..], &beside].concat()).json();
    let args = ["--composited", "--size", "800x480", "work"];
    let mut recorder = Recorder::new(&server, &args);
    phux(&server, &["rec", "mark", "--json", "here"]).json();
    tell(&recorder.child, libc::SIGINT);
    let (header, events, _) = recorder.ends();
    assert_eq!(
        (header.cols, header.rows),
        phux_record::cells_for_pixels(800, 480)
    );
    assert_eq!(of(&events, EventCode::Marker), ["begins", "here"]);
    let shown = played(&header, &events).join("\n");
    assert!(
        shown.contains("left") && shown.contains("beside"),
        "{shown}"
    );
}

#[test]
fn what_cannot_be_recorded_is_refused() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let gone = phux(&server, &["rec", "--json", "-o", "a.cast", "@999"]);
    assert_eq!(gone.refusal().0, "no_such_target");
    let gone = phux(&server, &["rec", "-o", "a.cast", "@999"]);
    assert!(gone.out.is_empty() && gone.code == Some(1), "{gone:?}");
    let fast = ["rec", "--json", "-o", "a.gif", "--speed-marked", "0.5", &at];
    assert_eq!(phux(&server, &fast).code, Some(2));
    assert!(!server.home.path().join("a.cast").exists());
    let short = ["rec", "-o", "a.cast", "--duration", "1", &at];
    let short = phux(&server, &short);
    assert_eq!(short.code, Some(0), "{short:?}");
    assert!(short.out.contains("a.cast"), "{short:?}");
}
