//! Prints phux's own answers for the golden tests in `blood/client/input`. `run.sh` builds it.
#![allow(dead_code, unused)]
mod input;

use phux_config::keybind::{Feed, Resolver, parse_chord_sequence};
use phux_protocol::input::{InputEvent, focus::FocusEvent, key::KeyAction, mouse::MouseAction};
use std::fmt::Write as _;
use std::io::Read as _;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).expect("hex"))
        .collect()
}

fn show(event: &InputEvent) -> String {
    match event {
        InputEvent::Key(k) => {
            let press = match k.action {
                KeyAction::Press => "",
                KeyAction::Repeat => "*",
                KeyAction::Release => "^",
            };
            let text = hex(k.text.as_deref().unwrap_or("").as_bytes());
            let plain = k.unshifted_codepoint.map_or("-".into(), |c| c.to_string());
            let (code, mods, used) = (k.key as u32, k.mods.bits(), k.consumed_mods.bits());
            format!("k{press}{code},{mods},{used},{text},{plain}")
        }
        InputEvent::Mouse(m) => {
            let kind = match m.action {
                MouseAction::Press => "d",
                MouseAction::Release => "u",
                MouseAction::Motion => "m",
            };
            format!("m{kind}{},{},{},{}", m.button as u32, m.mods.bits(), m.x, m.y)
        }
        InputEvent::Focus(f) => format!("f{}", u8::from(*f == FocusEvent::Gained)),
        InputEvent::Paste(p) => format!("p{}", hex(&p.data)),
        _ => "?".into(),
    }
}

fn decode(stdin: &str) {
    for line in stdin.lines() {
        let mut parser = input::StdinParser::new();
        let mut events = parser.feed(&unhex(line));
        events.extend(parser.flush());
        let shown: Vec<String> = events.iter().map(show).collect();
        println!("{line} {}", shown.join(" "));
    }
}

/// Cases are separated by lines of `====`. A case is a config, a line of `----`, then one key
/// sequence a line. `!mode NAME` and `!once NAME` enter a key mode, `!exit` leaves it.
fn keymap(stdin: &str) {
    for case in stdin.split("====\n").filter(|case| !case.trim().is_empty()) {
        let (config, keys) = case.split_once("----\n").expect("a case has keys");
        let parsed = phux_config::parse_with_defaults(config, std::path::Path::new("c.toml"));
        print!("{config}----\n");
        let Ok(parsed) = parsed else {
            println!("refused\n====");
            continue;
        };
        let (mut resolver, problems) = Resolver::new_lenient(&parsed.keybindings);
        for problem in problems {
            println!("! {problem}");
        }
        for line in keys.lines() {
            let mut shown = String::new();
            let words: Vec<&str> = line.split_whitespace().collect();
            match words[..] {
                ["!mode", name] => write!(shown, "{}", resolver.enter_mode(name, false)).unwrap(),
                ["!once", name] => write!(shown, "{}", resolver.enter_mode(name, true)).unwrap(),
                ["!exit"] => write!(shown, "{}", resolver.exit_mode()).unwrap(),
                _ => {
                    for chord in parse_chord_sequence(line).expect("chords") {
                        let word = match resolver.feed(chord) {
                            Feed::NoMatch => "none".to_owned(),
                            Feed::Partial => "more".to_owned(),
                            Feed::Swallowed => "eaten".to_owned(),
                            Feed::Resolved(action) => {
                                let args: Vec<String> =
                                    action.args.iter().map(|(k, v)| format!("{k}={v}")).collect();
                                format!("{}({})", action.action, args.join(","))
                            }
                        };
                        write!(shown, "{word} ").unwrap();
                    }
                }
            }
            println!("{line} -> {}", shown.trim_end());
        }
        println!("====");
    }
}

fn main() {
    let mut stdin = String::new();
    std::io::stdin().read_to_string(&mut stdin).expect("stdin");
    match std::env::args().nth(1).as_deref() {
        Some("decode") => decode(&stdin),
        Some("keymap") => keymap(&stdin),
        _ => eprintln!("usage: run.sh decode|keymap"),
    }
}
