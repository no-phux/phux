//! The CLI side of kind dispatch ([`phux_client::read`]): the refusals, as
//! usage errors, and the document branches of `phux snapshot` and
//! `phux wait`. A tree prints what `phux agent tree snapshot` prints, and a
//! surface or a document written to `--out` what `phux agent surface|doc
//! snapshot --out` prints.

use std::path::Path;
use std::process::ExitCode;

use phux_client::read::{self};
use phux_client::tree::{Document, Kind};

use crate::commands::agent::tree::print_document;

/// A typed document: to the file, else its text, or its size and type.
pub(crate) fn print_snapshot(json: bool, out: Option<&Path>, document: &Document) -> ExitCode {
    match out {
        None => print_unfiled(json, document),
        Some(_) => print_document(Kind::Document, json, out, document),
    }
}

/// A typed document with no `--out`: its text, or its size and type.
fn print_unfiled(json: bool, document: &Document) -> ExitCode {
    if json {
        outln!("{}", read::document_json(document));
        return ExitCode::SUCCESS;
    }
    if read::text_of(Kind::Document, document).is_some() {
        return print_document(Kind::Document, false, None, document);
    }
    outln!(
        "{} bytes of {} (seq {}); pass `--out FILE` to write it",
        document.bytes.len(),
        document.content_type.as_deref().unwrap_or("unknown type"),
        document.seq
    );
    ExitCode::SUCCESS
}
