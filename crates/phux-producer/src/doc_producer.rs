//! The producer loop `phux agent doc serve|folder|notifications` share:
//! open a typed document under a pane, publish whole documents, receive the
//! input intents viewers send, and re-adopt the document when a server
//! upgrade drops the connection (`docs/resource-kinds.md#publish-your-own-kind`).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::attach::AttachError;
use phux_client::tree::{self, DocumentInput, TreeError};
use phux_config::socket::default_socket_path;
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::FrameKind;
use serde_json::{Value, json};

use super::redial::Publisher;
use super::{SCHEMA_VERSION, mirror_pane, report, run_command};

/// One typed document this process produces.
pub(super) struct Producer {
    publisher: Publisher,
    resource: ResourceId,
    /// The newest document, published again after a redial.
    last: Option<Vec<u8>>,
    queued: VecDeque<DocumentInput>,
}

impl Producer {
    /// Open a document of `content_type` under `pane` (this process's own
    /// pane when `None`) and print its JSON line on stdout.
    pub(super) async fn open(
        socket: Option<PathBuf>,
        pane: Option<&str>,
        content_type: &str,
        name: Option<&str>,
        verb: &str,
    ) -> Result<Self, ExitCode> {
        let socket = socket.unwrap_or_else(default_socket_path);
        let parent = mirror_pane(&socket, pane, verb, false).await?;
        let mut publisher = Publisher::connect(socket, false).await?;
        let opened = tree::open_document(&mut publisher.conn, &parent, content_type, name)
            .await
            .map_err(|err| report(false, &err))?;
        outln!(
            "{}",
            json!({
                "schema_version": SCHEMA_VERSION,
                "event": "opened",
                "resource": phux_client::selector::format_terminal_id(&opened.resource),
                "parent": phux_client::selector::format_terminal_id(&opened.parent),
                "content_type": content_type,
                "name": name,
            })
        );
        Ok(Self {
            publisher,
            resource: opened.resource,
            last: None,
            queued: VecDeque::new(),
        })
    }

    /// Replace the document, redialing (and so re-adopting it) when the
    /// connection is lost.
    pub(super) async fn publish(&mut self, bytes: Vec<u8>) -> Result<(), TreeError> {
        let sent = self.publisher.publish(&self.resource, &bytes).await;
        self.queue_intents();
        sent?;
        self.last = Some(bytes);
        Ok(())
    }

    /// Wait for the next frame; cancel-safe, so it can sit in a
    /// `tokio::select!`. Hand what it returns to [`Self::settle`].
    pub(super) async fn recv(&mut self) -> Result<Option<FrameKind>, AttachError> {
        if !self.queued.is_empty() {
            return Ok(None);
        }
        self.publisher.conn.recv().await.map(Some)
    }

    /// The next intent, after acting on what [`Self::recv`] woke for: a
    /// lost connection is redialed and the newest document published again.
    /// A clipboard copy is refused here; a typed document has no clipboard.
    pub(super) async fn settle(
        &mut self,
        woke: Result<Option<FrameKind>, AttachError>,
    ) -> Result<Option<DocumentInput>, TreeError> {
        if let Some(frame) = woke.transpose() {
            if self.publisher.receive(frame).await?.is_none()
                && let Some(last) = self.last.take()
            {
                self.publish(last).await?;
            }
            self.queue_intents();
        }
        match self.queued.pop_front() {
            Some(DocumentInput::CopyClipboard { reply }) => {
                let refusal = Err("this document has no clipboard".to_owned());
                let sent = tree::answer_copy(
                    &mut self.publisher.conn,
                    &self.resource,
                    reply,
                    refusal,
                    &mut self.publisher.intents,
                )
                .await;
                self.queue_intents();
                sent.map(|()| None)
            }
            next => Ok(next),
        }
    }

    fn queue_intents(&mut self) {
        let mine = self
            .publisher
            .intents
            .drain(..)
            .filter(|i| i.resource == self.resource);
        self.queued.extend(mine.map(|i| i.input));
    }
}

/// `input` as the JSON line `phux agent doc serve` prints, or `None` for
/// the clipboard answers a producer never receives.
pub(super) fn intent_json(input: &DocumentInput) -> Option<Value> {
    let (intent, fields) = match input {
        DocumentInput::Navigate { url } => ("navigate", json!({ "url": url })),
        DocumentInput::Click { x, y } => ("click", json!({ "x": x, "y": y })),
        DocumentInput::Type { text } => ("type", json!({ "text": text })),
        DocumentInput::Key { key } => ("key", json!({ "key": key.name() })),
        DocumentInput::Scroll { dx, dy } => ("scroll", json!({ "dx": dx, "dy": dy })),
        DocumentInput::Paste { text, chord } => ("paste", json!({ "text": text, "chord": chord })),
        DocumentInput::Activate { node } => ("activate", json!({ "node": node })),
        DocumentInput::Drag { from, to } => (
            "drag",
            json!({ "from": [from.0, from.1], "to": [to.0, to.1] }),
        ),
        DocumentInput::CopyClipboard { .. }
        | DocumentInput::ClipboardText { .. }
        | DocumentInput::SelectAll
        | DocumentInput::CopySelection { .. } => return None,
    };
    let mut line = json!({ "schema_version": SCHEMA_VERSION, "event": "input", "intent": intent });
    if let (Some(line), Value::Object(fields)) = (line.as_object_mut(), fields) {
        line.extend(fields);
    }
    Some(line)
}

/// `phux agent doc serve`: produce a document over a pipe until stdin ends.
#[must_use]
pub fn serve(
    content_type: &str,
    name: Option<&str>,
    pane: Option<&str>,
    socket: Option<PathBuf>,
) -> ExitCode {
    run_command(async {
        let mut producer =
            Producer::open(socket, pane, content_type, name, "agent doc serve").await?;
        // A plain thread reads stdin: a blocked read on the runtime's pool
        // would hold the process open after the loop returns.
        let (tx, mut lines) = tokio::sync::mpsc::unbounded_channel();
        std::thread::spawn(move || {
            for line in std::io::stdin().lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    return;
                }
            }
        });
        loop {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => return Ok(ExitCode::SUCCESS),
                woke = producer.recv() => {
                    let input = producer.settle(woke).await.map_err(|err| report(false, &err))?;
                    if let Some(line) = input.as_ref().and_then(intent_json) {
                        outln!("{line}");
                    }
                },
                line = lines.recv() => {
                    let Some(line) = line else { return Ok(ExitCode::SUCCESS) };
                    let bytes = match serve_line(&line) {
                        Ok(Some(bytes)) => bytes,
                        Ok(None) => continue,
                        Err(why) => {
                            eprintln!("phux agent doc serve: skipped a line: {why}");
                            continue;
                        }
                    };
                    match producer.publish(bytes).await {
                        Ok(()) => {}
                        Err(err @ TreeError::Invalid(_)) => {
                            eprintln!("phux agent doc serve: refused: {err}");
                        }
                        Err(err) => return Err(report(false, &err)),
                    }
                }
            }
        }
    })
}

/// The document one stdin line carries: `{"text": ...}` or
/// `{"base64": ...}`; a blank line carries none.
fn serve_line(line: &str) -> Result<Option<Vec<u8>>, String> {
    use base64::Engine as _;

    if line.trim().is_empty() {
        return Ok(None);
    }
    let value: serde_json::Value = serde_json::from_str(line).map_err(|err| err.to_string())?;
    if let Some(text) = value["text"].as_str() {
        return Ok(Some(text.as_bytes().to_vec()));
    }
    if let Some(b64) = value["base64"].as_str() {
        let engine = base64::engine::general_purpose::STANDARD;
        return engine.decode(b64).map(Some).map_err(|err| err.to_string());
    }
    Err("expected {\"text\": ...} or {\"base64\": ...}".to_owned())
}

#[cfg(test)]
mod tests {
    use phux_client::tree::DocumentKey;

    use super::*;

    #[test]
    fn intents_print_as_flat_json_lines() {
        let line = intent_json(&DocumentInput::Click { x: 3, y: 4 }).expect("click");
        assert_eq!(line["event"], "input");
        assert_eq!(line["intent"], "click");
        assert_eq!((line["x"].as_u64(), line["y"].as_u64()), (Some(3), Some(4)));
        let key = intent_json(&DocumentInput::Key {
            key: DocumentKey::Enter,
        });
        assert_eq!(key.expect("key")["key"], "Enter");
        assert!(intent_json(&DocumentInput::CopyClipboard { reply: 1 }).is_none());
    }

    #[test]
    fn a_serve_line_is_text_or_base64() {
        assert_eq!(
            serve_line(r##"{"text":"# hi"}"##),
            Ok(Some(b"# hi".to_vec()))
        );
        assert_eq!(serve_line(r#"{"base64":"aGk="}"#), Ok(Some(b"hi".to_vec())));
        assert_eq!(serve_line("  "), Ok(None));
        assert!(serve_line(r#"{"other":1}"#).is_err());
        assert!(serve_line("not json").is_err());
    }
}
