//! A document: a text or a picture that somebody gave, shown as it is.
//!
//! Its content comes through [`WRITE`] and never as the name of a file, so
//! whoever may open one reads nothing of this computer by it. This only keeps
//! what it was given, and says it again.

use std::path::{Path, PathBuf};

use phux_core::block::{Opaque, Outcome};
use phux_protocol::v2::host::open::{Named, WRITE};
use phux_protocol::v2::host::{TEXT, TextAsked};
use phux_resource::creator::{
    Body, Call, CallFailed, InputVerdict, NewSnapshot, Report, Rows, Start, StartSummary, Status,
    Tag, status_line,
};
use phux_tile::given::{answer, args, content, keep, left, refused, rows};
use phux_tile::{Kind, Order, Said, Voice, failed_at};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::declare::{CONTENT, FORMATS, declaration};

/// Hold the documents of the server at `socket` until none is left. If another
/// program does that already, there is nothing to do.
///
/// # Errors
///
/// It cannot keep its files beside the socket, or the server says no.
pub async fn run(socket: &Path) -> Result<(), String> {
    phux_tile::run(socket, Documents).await
}

struct Documents;

impl Kind for Documents {
    const FOLDER: &'static str = "documents";

    fn declaration(&self) -> Value {
        declaration()
    }

    fn review(&self, _: &str, saved: Opaque, kept: Option<&Opaque>) -> (Opaque, StartSummary) {
        let options: Named = serde_json::from_slice(&saved.bytes).unwrap_or_default();
        let summary = StartSummary {
            whole: Some(left(&options.name, kept)),
            ..StartSummary::default()
        };
        (saved, summary)
    }

    fn begin(&self, start: Start, _: PathBuf, voice: Voice, told: mpsc::UnboundedReceiver<Order>) {
        tokio::task::spawn_local(lives(start, voice, told));
    }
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
async fn lives(start: Start, voice: Voice, mut told: mpsc::UnboundedReceiver<Order>) {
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
        let options: Named =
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
        Ok(answer(&json!({})))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_left_in_it_is_said() {
        let given = |format: &str, bytes: &str| Opaque {
            format: format.into(),
            bytes: bytes.as_bytes().to_vec().into(),
        };
        let said = || given("application/json", r#"{"name": "plan\n"}"#);
        let whole = |kept| Documents.review("document", said(), kept).1.whole;
        let kept = given("text/plain", "abc");
        let left = "plan\\u{a}\nwith what an earlier run left in it: 3 bytes of text/plain";
        assert_eq!(whole(Some(&kept)).as_deref(), Some(left));
        assert!(whole(None).is_some_and(|whole| whole.ends_with("nothing in it yet")));
    }
}
