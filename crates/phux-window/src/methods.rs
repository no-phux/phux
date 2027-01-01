//! What can be asked of a screen by name.

use std::io::Error;
use std::time::Duration;

use phux_resource::creator::{Call, CallFailed};
use phux_tile::{Said, Voice, named};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::io::AsyncReadExt as _;
use tokio::net::unix::pipe::Receiver;

use crate::declare::FORMAT;
use crate::view::{TAP, View};

type Why = Box<dyn std::error::Error>;

/// Places that a drag goes through, and how long it stays at each: a program
/// sees movement only over time.
const STEPS: u32 = 8;
const STAYS: Duration = Duration::from_millis(8);
/// How long a program has to say what it copied, and how much that may be.
const SAYS_WITHIN: Duration = Duration::from_secs(5);
const MOST: u64 = 4 * 1024 * 1024;

#[derive(Deserialize)]
struct Text {
    text: String,
}

#[derive(Deserialize)]
struct Named {
    key: String,
}

#[derive(Deserialize)]
struct At {
    x: f64,
    y: f64,
}

/// Something of the tree, by its `id`.
#[derive(Deserialize)]
pub(crate) struct Node {
    pub(crate) node: String,
}

#[derive(Deserialize)]
struct By {
    dx: f64,
    dy: f64,
    /// Where the pointer is; the middle when it is nowhere.
    x: Option<f64>,
    y: Option<f64>,
}

#[derive(Deserialize)]
struct Drag {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}

pub(crate) fn args<T: DeserializeOwned>(call: &Call) -> Result<T, CallFailed> {
    let read = serde_json::from_slice(&call.args.bytes);
    read.map_err(|why| CallFailed::Refused {
        why: why.to_string(),
    })
}

pub(crate) fn failed(why: impl Into<Why>) -> CallFailed {
    CallFailed::Failed {
        why: why.into().to_string(),
    }
}

impl View {
    /// Do what `call` names, and answer once it is done. Its places are in
    /// pixels of the picture.
    pub(crate) async fn asked(&mut self, request: u64, call: &Call) -> Result<(), CallFailed> {
        match call.method.as_str() {
            "copy" => return self.copies(request),
            "click" => {
                let At { x, y } = args(call)?;
                self.clicks(x, y).await?;
            }
            "drag" => self.drags(&args(call)?).await?,
            "type" => {
                let Text { text } = args(call)?;
                let acts = self.keyboard.types(&text);
                self.screen.acts(&acts).map_err(failed)?;
            }
            "paste" => {
                let Text { text } = args(call)?;
                self.pastes(text).map_err(failed)?;
            }
            "key" => {
                let Named { key } = args(call)?;
                let events = named(&key).map_err(|why| CallFailed::Refused { why })?;
                for event in events {
                    let acts = self.keyboard.did(&event);
                    self.screen.acts(&acts).map_err(failed)?;
                }
                tokio::time::sleep(TAP).await;
                self.screen.acts(&self.keyboard.rest()).map_err(failed)?;
            }
            "scroll" => {
                let By { dx, dy, x, y } = args(call)?;
                let middle = <[u32; 2]>::from(self.sides()).map(|side| f64::from(side) / 2.0);
                self.at(x.unwrap_or(middle[0]), y.unwrap_or(middle[1]))
                    .map_err(failed)?;
                let dense = f64::from(self.scale()) / 100.0;
                self.screen.wheel(dx / dense, dy / dense).map_err(failed)?;
            }
            other => {
                let why = format!("a screen has no {other}");
                return Err(CallFailed::Refused { why });
            }
        }
        says(&self.voice, request, &json!({}));
        Ok(())
    }

    pub(crate) async fn clicks(&self, x: f64, y: f64) -> Result<(), CallFailed> {
        self.at(x, y).map_err(failed)?;
        self.presses(true)?;
        tokio::time::sleep(TAP).await;
        self.presses(false)
    }

    fn presses(&self, is_down: bool) -> Result<(), CallFailed> {
        self.screen.button(0, is_down).map_err(failed)
    }

    pub(crate) const fn scale(&self) -> u16 {
        match self.size.scale {
            Some(scale) => scale,
            None => 100,
        }
    }

    async fn drags(&self, drag: &Drag) -> Result<(), CallFailed> {
        self.at(drag.x1, drag.y1).map_err(failed)?;
        self.presses(true)?;
        for step in 1..=STEPS {
            tokio::time::sleep(STAYS).await;
            let part = f64::from(step) / f64::from(STEPS);
            let between = |from: f64, to: f64| (to - from).mul_add(part, from);
            self.at(between(drag.x1, drag.x2), between(drag.y1, drag.y2))
                .map_err(failed)?;
        }
        self.presses(false)
    }

    /// Say what is marked there, or was copied last.
    fn copies(&self, request: u64) -> Result<(), CallFailed> {
        let from = self.screen.copied().map_err(failed)?;
        let from = from.ok_or_else(|| failed("nothing is marked or copied there"))?;
        let from = Receiver::from_file(from).map_err(failed)?;
        let voice = self.voice.clone();
        tokio::task::spawn_local(async move {
            let mut text = Vec::new();
            let mut from = from.take(MOST);
            let read = from.read_to_end(&mut text);
            let read = tokio::time::timeout(SAYS_WITHIN, read).await;
            let read = read.unwrap_or_else(|_| Err(Error::other("the program does not say it")));
            match read {
                Ok(_) => {
                    let text = String::from_utf8_lossy(&text);
                    says(&voice, request, &json!({"text": text}));
                }
                Err(why) => voice.say(Said::Answer(request, Err(failed(why)))),
            }
        });
        Ok(())
    }
}

pub(crate) fn says(voice: &Voice, request: u64, value: &Value) {
    let answer = phux_core::block::Opaque {
        format: FORMAT.into(),
        bytes: value.to_string().into_bytes().into(),
    };
    voice.say(Said::Answer(request, Ok(answer)));
}
