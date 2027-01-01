//! The document `phux doctor --json` prints.

use serde::Serialize;
use serde_json::Value;

use crate::agent::document::V1;

/// `phux doctor --json` and `phux_doctor`: every health check's verdict.
#[derive(Debug, Serialize)]
pub struct DoctorDocument<'a> {
    /// Document version.
    pub schema_version: V1,
    /// Whether no check failed.
    pub ok: bool,
    /// How many checks failed.
    pub failed: usize,
    /// One row per check; names repeat.
    pub checks: Vec<DoctorCheck<'a>>,
    /// What works on this host.
    pub checklist: Value,
}

/// One health check's verdict.
#[derive(Debug, Serialize)]
pub struct DoctorCheck<'a> {
    /// The check's stable name.
    pub name: &'static str,
    /// `pass`, `warn` or `fail`.
    pub status: &'static str,
    /// What was found, and where.
    pub detail: &'a str,
    /// What to do about it, when there is something to do.
    pub hint: Option<&'a str>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `phux doctor --json` keeps the keys, and their order, of the `json!`
    /// literal the typed document replaced.
    #[test]
    fn the_doctor_document_keeps_its_keys_in_order() {
        let doc = DoctorDocument {
            schema_version: V1,
            ok: false,
            failed: 1,
            checks: vec![DoctorCheck {
                name: "server-health",
                status: "fail",
                detail: "crash-loop",
                hint: None,
            }],
            checklist: serde_json::json!({}),
        };
        assert_eq!(
            serde_json::to_string(&doc).ok().as_deref(),
            Some(concat!(
                r#"{"schema_version":1,"ok":false,"failed":1,"checks":[{"name":"server-health","#,
                r#""status":"fail","detail":"crash-loop","hint":null}],"#,
                r#""checklist":{}}"#,
            ))
        );
    }
}
