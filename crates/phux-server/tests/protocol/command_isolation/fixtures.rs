//! Shared inputs for the Unix socket and real QUIC command-isolation tests.

use std::path::Path;

use phux_protocol::ids::{FileUploadId, ResourceId};
use phux_protocol::input::InputEvent;
use phux_protocol::input::paste::{PasteEvent, PasteTrust};
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue};
use sha2::{Digest, Sha256};

pub(super) const LINE_RECORDER: &str =
    "stty -echo; while IFS= read -r line; do printf '%s\\n' \"$line\" >> \"$1\"; done";

pub(super) fn paste(bytes: &[u8]) -> InputEvent {
    InputEvent::Paste(PasteEvent {
        trust: PasteTrust::Trusted,
        data: bytes.to_vec(),
    })
}

pub(super) fn blocking_transcriber(started: &Path, release: &Path) -> Vec<String> {
    vec![
        "/bin/sh".to_owned(),
        "-c".to_owned(),
        "label=$(cat \"$1\"); printf '%s %s\\n' \"$label\" \"$$\" >> \"$2\"; \
         while [ ! -e \"$3\" ]; do sleep 0.01; done; printf '%s\\n' \"$label\""
            .to_owned(),
        "sh".to_owned(),
        "{path}".to_owned(),
        started.display().to_string(),
        release.display().to_string(),
    ]
}

pub(super) fn marker_entry(lines: &[String], label: &str) -> Option<u32> {
    lines
        .iter()
        .find_map(|line| line.strip_prefix(label)?.strip_prefix(' ')?.parse().ok())
}

pub(super) fn put_file(upload_id: FileUploadId, terminal_id: ResourceId, bytes: &[u8]) -> Command {
    Command::PutFile {
        upload_id,
        terminal_id,
        extension: "wav".to_owned(),
        offset: 0,
        data: bytes.to_vec().into(),
        final_chunk: true,
        sha256: Some(Sha256::digest(bytes).into()),
    }
}

pub(super) const fn transcribe(upload_id: FileUploadId, terminal_id: ResourceId) -> Command {
    Command::Transcribe {
        upload_id,
        terminal_id,
    }
}

pub(super) fn transcript(result: CommandResult) -> String {
    let CommandResult::OkWith(CommandValue::Json(json)) = result else {
        panic!("TRANSCRIBE failed: {result:?}");
    };
    let value: serde_json::Value = serde_json::from_str(&json).expect("TRANSCRIBE JSON");
    value["text"].as_str().expect("transcript text").to_owned()
}
