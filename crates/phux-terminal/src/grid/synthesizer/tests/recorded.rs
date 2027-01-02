//! Pictures of this synthesizer, which the one in `blood/terminal` has to draw
//! byte for byte. `RECORD_PICTURES=1` writes them again.

use std::fmt::Write as _;
use std::path::Path;

use super::super::random_vt::{Rng, random_vt};
use super::*;

const SIZE: (u16, u16) = (12, 5);

/// What a program wrote, and how many lines of history the picture has.
fn cases() -> Vec<(String, u32)> {
    let image = "\x1b_Ga=T,f=32,s=1,v=2,i=7,c=2,r=3;AQIDBAUGBwg=\x1b\\";
    let mut all: Vec<(String, u32)> = [
        ("", 9),
        ("plain\r\n\x1b[1;31mred\x1b[0m \x1b]2;title\x07end", 9),
        ("one\r\ntwo\r\nthree\r\nfour\r\nfive\r\nsix\r\nseven", 9),
        ("one\r\ntwo\r\nthree\r\nfour\r\nfive\r\nsix\r\nseven", 1),
        ("one\r\ntwo\r\nthree\r\nfour\r\nfive\r\nsix\r\nseven", 0),
        ("a line that goes on and on over every edge that there is in here, to the end", 9),
        ("12345678901\u{6f22}\u{5b57}\u{6f22}\u{5b57}\u{6f22}\u{5b57}\u{6f22}\u{5b57}\u{6f22}1\r\n2\r\n3\r\n4\r\n5", 9),
        ("shell\x1b[?1049h\x1b[2;3Heditor\x1b[?1000h\x1b[?1006h\x1b[?25l\x1b[5 q", 9),
        ("\x1b[?2004h\x1b[?1004h\x1b[?1007l\x1b[3 q\x1b[44m\x1b[K", 9),
        ("\x1b]4;1;#123456;200;#0a0b0c\x07\x1b]11;#010203\x07\x1b[31mred", 9),
        ("\x1b[?1049h\x1b]10;#040506\x07\x1b]12;#070809\x07\x1b]4;3;#010203\x07\x1b]104;3\x07text", 9),
        ("\x1b]8;;https://example.invalid\x1b\\link\x1b]8;;\x1b\\ \x1b[4:3;58:5:9mcurly", 9),
    ]
    .map(|(wrote, lines)| (wrote.to_owned(), lines))
    .into();
    for (before, after) in [
        ("", ""),
        ("\x1b[2;4H", ""),
        ("\x1b[4;1H", "\r\n\n\n\n"),
        ("\x1b[3;11H", "\x1b_Ga=p,i=7,p=3,w=1,h=1,X=3,Y=5,z=-2\x1b\\"),
        ("", "\x1b_Ga=d,d=i,i=7\x1b\\\x1b_Ga=p,i=7,U=1,c=2,r=2\x1b\\"),
    ] {
        all.push((format!("{before}{image}{after}"), 9));
    }
    for seed in 1..=70 {
        let mut rng = Rng::new(seed);
        let steps = 4 + rng.below(20);
        let mut wrote = Vec::new();
        for _ in 0..steps {
            wrote.extend(random_vt(&mut rng, SIZE.0, SIZE.1));
        }
        if let Ok(wrote) = String::from_utf8(wrote) {
            all.push((wrote, 100));
        }
    }
    all
}

/// One line of text for bytes of any kind.
fn escaped(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut line, byte| {
        match byte {
            b'\\' => line.push_str("\\\\"),
            0x1b => line.push_str("\\E"),
            0x20..=0x7e => line.push(char::from(*byte)),
            _ => drop(write!(line, "\\{byte:02x}")),
        }
        line
    })
}

#[test]
fn blood_draws_the_same_pictures() -> Result<(), Box<dyn std::error::Error>> {
    // They were made with Blood's engine, and for libghostty's the rows are written otherwise.
    if super::super::snapshot::loses_wraps() {
        assert!(std::env::var_os("PHUX_TEST_REQUIRE_BLOOD_ENGINE").is_none());
        return Ok(());
    }
    let synth = SnapshotSynthesizer::new()?;
    let mut files = vec![String::new()];
    for (wrote, lines) in cases() {
        let mut terminal = fresh(SIZE.0, SIZE.1);
        kitty_replay::configure_terminal_for_kitty_graphics(&mut terminal)?;
        terminal.resize(SIZE.0, SIZE.1, 8, 16)?;
        terminal.vt_write(wrote.as_bytes());
        let drawn = synth.synthesize_with_scrollback(&terminal, Some(lines));
        let drawn = drawn?;
        let all = [drawn.scrollback, drawn.bytes].concat();
        let case = format!(
            "{lines}\n{}\n{}\n",
            escaped(wrote.as_bytes()),
            escaped(&all)
        );
        // No file is larger than people read.
        if files
            .last()
            .is_none_or(|file| file.len() + case.len() > 19_000)
        {
            files.push(String::new());
        }
        let last = files.last_mut().ok_or("no file")?;
        last.push_str(&case);
    }
    let made = Path::new(&std::env::var_os("CARGO_MANIFEST_DIR").ok_or("not run by cargo")?)
        .join("../../blood/terminal/made");
    for (n, file) in files.iter().enumerate() {
        let path = made.join(format!("pictures_{n}.txt"));
        if std::env::var_os("RECORD_PICTURES").is_some() {
            std::fs::write(&path, file)?;
        }
        let recorded = std::fs::read_to_string(&path)?;
        assert!(
            recorded == *file,
            "{} is not what is drawn now",
            path.display()
        );
    }
    Ok(())
}
