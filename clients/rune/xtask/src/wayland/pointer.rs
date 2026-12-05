//! `wayland-pointer WIDTH HEIGHT  at X Y | down | up | click | wait SECONDS ...`: a mouse
//! for a wlroots compositor, over the raw Wayland wire, where no tool that speaks
//! wlr-virtual-pointer is packaged. Coordinates are the output's logical pixels.

#[cfg(test)]
mod tests;

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::Duration;

use anyhow::{Context as _, Result, bail, ensure};

const MANAGER: &str = "zwlr_virtual_pointer_manager_v1";
/// `BTN_LEFT`.
const LEFT: u32 = 0x110;

pub(crate) fn main(args: Vec<String>) -> Result<u8> {
    let var = |name| std::env::var_os(name).context(format!("{name} is not set"));
    let path = PathBuf::from(var("XDG_RUNTIME_DIR")?).join(var("WAYLAND_DISPLAY")?);
    let socket = UnixStream::connect(&path).context(path.display().to_string())?;
    let clock = || nix::time::clock_gettime(nix::time::ClockId::CLOCK_MONOTONIC);
    // Event times are milliseconds of CLOCK_MONOTONIC, wrapped to 32 bits.
    #[allow(clippy::cast_possible_truncation)]
    let now = || clock().map_or(0, |now| Duration::from(now).as_millis() as u32);
    drive(socket, args, now)?;
    Ok(0)
}

fn number(words: &mut impl Iterator<Item = String>) -> Result<u32> {
    let word = words.next().context("a number is missing")?;
    word.parse()
        .context(format!("{word:?} is not a pixel count"))
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// A Wayland string: its length with the NUL, then the bytes, NUL-padded to 4.
fn string(text: &str) -> Vec<u8> {
    let raw = [text.as_bytes(), &[0]].concat();
    let length = u32::try_from(raw.len()).unwrap_or(u32::MAX);
    [
        words(&[length]),
        raw.clone(),
        vec![0; (4 - raw.len() % 4) % 4],
    ]
    .concat()
}

/// One client connection: little-endian messages, object ids from 2.
struct Wire<S> {
    socket: S,
    next_id: u32,
}

impl<S: Read + Write> Wire<S> {
    const fn new_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id - 1
    }

    fn send(&mut self, object: u32, opcode: u16, payload: &[u8]) -> Result<()> {
        let size = u16::try_from(8 + payload.len())?;
        let mut message = words(&[object, u32::from(opcode) | u32::from(size) << 16]);
        message.extend(payload);
        Ok(self.socket.write_all(&message)?)
    }

    /// `wl_display.sync`, then read until its callback fires; events before
    /// it go to `on_event` as object, opcode and body; later ones are dropped.
    fn roundtrip(&mut self, mut on_event: impl FnMut(u32, u16, &[u8])) -> Result<()> {
        let callback = self.new_id();
        self.send(1, 0, &words(&[callback]))?;
        let (mut buf, mut chunk) = (Vec::new(), [0; 4096]);
        loop {
            while let Some(&[a, b, c, d, op0, op1, size0, size1]) = buf.get(..8) {
                let (object, size) = (u32::from_le_bytes([a, b, c, d]), [size0, size1]);
                let size = usize::from(u16::from_le_bytes(size));
                ensure!(size >= 8, "a malformed {size}-byte message");
                let Some(body) = buf.get(8..size) else { break };
                if object == callback {
                    return Ok(());
                }
                on_event(object, u16::from_le_bytes([op0, op1]), body);
                buf.drain(..size);
            }
            let read = self.socket.read(&mut chunk)?;
            ensure!(read > 0, "the compositor closed the connection");
            buf.extend_from_slice(&chunk[..read]);
        }
    }

    /// A pointer request, its frame, and a roundtrip.
    fn act(&mut self, pointer: u32, opcode: u16, args: &[u32]) -> Result<()> {
        self.send(pointer, opcode, &words(args))?;
        self.send(pointer, 4, &[])?;
        self.roundtrip(|_, _, _| {})
    }
}

/// Bind the virtual pointer, then play `args`: WIDTH HEIGHT and the words.
fn drive<S: Read + Write>(socket: S, args: Vec<String>, now: impl Fn() -> u32) -> Result<()> {
    let mut args = args.into_iter();
    let size = [number(&mut args)?, number(&mut args)?];
    let mut wire = Wire { socket, next_id: 2 };
    let registry = wire.new_id();
    wire.send(1, 1, &words(&[registry]))?;
    let (mut name, manager) = (None, string(MANAGER));
    // A `wl_registry.global` is the global's name, then its interface.
    wire.roundtrip(|object, opcode, body| {
        if let [a, b, c, d, interface @ ..] = body
            && (object, opcode) == (registry, 0)
            && interface.starts_with(&manager)
        {
            name = Some(u32::from_le_bytes([*a, *b, *c, *d]));
        }
    })?;
    let name = name.context("this compositor has no wlr-virtual-pointer")?;
    let manager = wire.new_id();
    let bind = [words(&[name]), string(MANAGER), words(&[1, manager])].concat();
    wire.send(registry, 0, &bind)?;
    let pointer = wire.new_id();
    wire.send(manager, 0, &words(&[0, pointer]))?;
    wire.roundtrip(|_, _, _| {})?;
    let button = |wire: &mut Wire<S>, state| wire.act(pointer, 2, &[now(), LEFT, state]);
    while let Some(word) = args.next() {
        match word.as_str() {
            "at" => {
                let at = [now(), number(&mut args)?, number(&mut args)?];
                wire.act(pointer, 1, &[&at[..], &size].concat())?;
            }
            "down" => button(&mut wire, 1)?,
            "up" => button(&mut wire, 0)?,
            "click" => {
                button(&mut wire, 1)?;
                sleep(Duration::from_millis(30));
                button(&mut wire, 0)?;
            }
            "wait" => {
                let seconds = args.next().unwrap_or_default();
                let pause = seconds
                    .parse()
                    .ok()
                    .and_then(|s| Duration::try_from_secs_f64(s).ok());
                sleep(pause.context(format!("{seconds:?} is not a wait"))?);
            }
            _ => bail!("unknown word {word}"),
        }
        sleep(Duration::from_millis(50));
    }
    Ok(())
}
