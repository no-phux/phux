//! A document: a text or a picture that somebody gave, shown as it is.
//!
//! Its content comes through [`WRITE`] and never as the name of a file, so
//! whoever may open one reads nothing of this computer by it. No browser and no
//! folder of its own: this only keeps what it was given, and says it again.

use phux_core::block::{Opaque, Outcome};
use phux_protocol::v2::host::{TEXT, TextAsked};
use phux_resource::creator::{
    Body, Call, CallFailed, InputVerdict, MAX_SNAPSHOT_BYTES, NewSnapshot, Report, Rows, Start,
    Status, Tag, status_line,
};
use phux_tile::{Order, Said, Voice, failed_at};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::declare::CONTENT;
use crate::methods::{answer, args, refused, rows};

/// The method that gives a tile its content. The argument is the content
/// itself, and its format says what it is.
pub const WRITE: &str = "write";
/// Up to this much is kept with the block, and is there after a restart.
pub const KEPT_BYTES: usize = phux_core::block::MAX_SAVED_BYTES;
/// What a document may be.
pub const FORMATS: [&str; 7] = [
    "text/markdown",
    "text/plain",
    "application/json",
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
];

/// What is a page, and needs a browser.
pub const HTML: &str = "text/html";
/// The same, from somebody who means it to have no network: a page that has it
/// does not take it.
pub const HTML_ALONE: &str = "text/html;network=none";

/// How a document is opened.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Options {
    /// What it is called.
    pub(crate) name: String,
}

/// The content of a call, unless a document cannot be that.
pub(crate) fn content(given: Opaque, formats: &[&str]) -> Result<Opaque, CallFailed> {
    let format = &*given.format;
    if !formats.contains(&format) {
        let format = format.escape_default().take(80).collect::<String>();
        return Err(refused(format!("it cannot show {format}")));
    }
    if given.bytes.len() > MAX_SNAPSHOT_BYTES {
        let most = MAX_SNAPSHOT_BYTES / (1024 * 1024);
        return Err(refused(format!("that is more than {most} MiB")));
    }
    if !format.starts_with("image/") && std::str::from_utf8(&given.bytes).is_err() {
        return Err(refused(format!("that is no {format}: it is not UTF-8")));
    }
    Ok(given)
}

struct Document {
    output: Tag,
    voice: Voice,
    name: String,
    content: Option<Opaque>,
    /// Its text, once somebody looked for something in it.
    rows: Option<Rows>,
    /// The server has not taken the last one yet.
    is_busy: bool,
    /// The server does not have what is here.
    is_new: bool,
}

/// Hold a document until it is closed.
pub(crate) async fn run(start: Start, voice: Voice, mut told: mpsc::UnboundedReceiver<Order>) {
    let mut document = match Document::new(start, voice.clone()) {
        Ok(document) => document,
        Err(why) => return voice.say(failed_at("options", why)),
    };
    voice.say(Said::Started(Ok(())));
    document.tell_status();
    document.show();
    while let Some(order) = told.recv().await {
        match order {
            Order::Call(request, call) => {
                let answer = document.asked(*call);
                voice.say(Said::Answer(request, answer));
            }
            Order::Taken(_) => document.is_busy = false,
            Order::Again => {
                document.is_busy = false;
                document.is_new = true;
                document.tell_status();
            }
            Order::Input(input) => {
                if let Some(operation) = input.operation {
                    let why = "a document takes no keys".to_owned();
                    let verdict = InputVerdict::Refused { why };
                    let taken = Report::InputTaken { operation, verdict };
                    voice.say(Said::Report(taken));
                }
            }
            Order::Stop(_) => break,
            _ => {}
        }
        document.show();
    }
    voice.say(Said::Over(Outcome::Finished { ok: true }));
}

impl Document {
    fn new(start: Start, voice: Voice) -> Result<Self, String> {
        let options: Options =
            serde_json::from_slice(&start.options.bytes).map_err(|why| why.to_string())?;
        let content = start.saved;
        Ok(Self {
            output: Tag::new(CONTENT).map_err(|why| why.to_string())?,
            voice,
            name: options.name,
            is_new: content.is_some(),
            content,
            rows: None,
            is_busy: false,
        })
    }

    fn tell_status(&self) {
        let status = Status {
            title: status_line(&self.name),
            ..Status::default()
        };
        self.voice.say(Said::Report(Report::BlockStatus(status)));
    }

    fn asked(&mut self, call: Call) -> Result<Opaque, CallFailed> {
        if call.method.as_str() == TEXT {
            return self.text(&call);
        }
        if call.method.as_str() != WRITE {
            return Err(refused(format!("a document has no {}", call.method)));
        }
        let content = content(call.args, &FORMATS)?;
        self.voice.say(keep(&content));
        self.content = Some(content);
        self.rows = None;
        self.is_new = true;
        Ok(answer(&serde_json::json!({})))
    }

    /// The text as it was given. What a picture shows nobody can read.
    fn text(&mut self, call: &Call) -> Result<Opaque, CallFailed> {
        let TextAsked { up, .. } = args(call)?;
        let given = self.content.as_ref().map_or("", |content| {
            // It was looked at when it came.
            let is_text = !content.format.starts_with("image/");
            let text = is_text.then(|| std::str::from_utf8(&content.bytes));
            text.and_then(Result::ok).unwrap_or_default()
        });
        let all = self.rows.get_or_insert_with(|| Rows::new(given));
        rows(all, up)
    }

    /// Give the server the newest, once it has the one before.
    fn show(&mut self) {
        let Some(content) = self.content.as_ref().filter(|_| self.is_new) else {
            return;
        };
        if self.is_busy {
            return;
        }
        let Ok(format) = Tag::new(&*content.format) else {
            return;
        };
        self.is_new = false;
        self.is_busy = true;
        let snapshot = NewSnapshot {
            format,
            size: None,
            body: Body(content.bytes.clone()),
        };
        self.voice.say(Said::Picture(self.output.clone(), snapshot));
    }
}

/// Have the server keep it. Of one that is too large, nothing: an older one
/// must not come back in its place.
pub(crate) fn keep(content: &Opaque) -> Said {
    let saved = if content.bytes.len() <= KEPT_BYTES {
        content.clone()
    } else {
        Opaque {
            format: "text/plain".into(),
            bytes: b"This was too large to be kept over a restart. Show it again."
                .as_slice()
                .into(),
        }
    };
    Said::Report(Report::BlockKeep { saved })
}
