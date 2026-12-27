//! Thin headless upload consumer. File retention and replay belong to the managed helper.
use std::process::ExitCode;

use phux_client::upload::{UploadOutcome, UploadReceipt};

/// The file path or the extension is not one an upload can start with.
pub(crate) fn source_error(
    file: &std::path::Path,
    extension: Option<&str>,
) -> Option<&'static str> {
    let bad_ext = extension.is_some_and(|ext| {
        ext.is_empty() || ext.len() > 16 || !ext.bytes().all(|byte| byte.is_ascii_alphanumeric())
    });
    (file.as_os_str().is_empty() || bad_ext).then_some(
        "the file path must not be empty and extension must be 1–16 ASCII alphanumeric characters",
    )
}

pub(crate) fn print_receipt(receipt: &UploadReceipt, json: bool) -> ExitCode {
    let completed = receipt.outcome == UploadOutcome::Completed;
    if json {
        let document = phux_client::upload::UploadDocument {
            schema_version: phux_client::agent::document::V1,
            receipt,
        };
        outln!("{}", serde_json::json!(document));
    } else if let Some(path) = &receipt.path {
        outln!("{path}");
    }
    if completed {
        ExitCode::SUCCESS
    } else {
        let outcome = match receipt.outcome {
            phux_client::upload::UploadOutcome::Refused => "refused",
            _ => "outcome unknown",
        };
        warn!(
            "upload {outcome}: {}; do not blindly retry",
            receipt.message
        );
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    
    
    
    

}
