//! Carried values to and from their blob rows: the one file here that names
//! the crates they come from.

use phux_agent_session::{asked, session, state};
use phux_protocol::{ids, native_agent};
use phux_terminal_api::handoff::RedactedToken;

use crate::org_store::v1::{Stored, stored_enum, stored_struct};
use crate::upgrade::blob::v1 as row;

stored_struct! {
    phux_core::Authority => row::Authority { id, inbox_session }
    asked::AskedState => row::AskedState { source, payload }
    asked::AskedPayload => row::AskedPayload {
        id, question, suggestions, elapsed_seconds, resource,
    }
    state::Marks => row::Marks { declared, detector_owned, explicit_identity, explicit_kind }
    session::NativeAppendAccepted => row::NativeAppendAccepted { identity, accepted }
    session::NativeAppendIdentity => row::NativeAppendIdentity { id, fingerprint }
    session::AppendAccepted => row::AppendAccepted { first_seq, last_seq, ts_ms, evidence, ask }
    session::StreamAsk => row::StreamAsk { id, question, suggestions }
    native_agent::SpawnNativeAgent => row::SpawnNativeAgent {
        session, backend, provider, command, cwd, env, native_id, guardian, guardian_key,
        guardian_expected,
    }
    native_agent::NativeCommand => row::NativeCommand { operation_id, activation, intent }
    native_agent::questions::QuestionRef => row::QuestionRef {
        authority, conversation, activation, id, revision,
    }
    native_agent::NativeCommandResult => row::NativeCommandResult {
        operation_id, disposition, detail,
    }
    super::super::NativePublication => row::NativePublication { id, fingerprint, receipt, view }
    native_agent::NativePublicationReceipt => row::NativePublicationReceipt {
        publication_id, first_seq, last_seq,
    }
    native_agent::NativeView => row::NativeView {
        activation, backend, capabilities, connected, turn_id, provider_session_id, questions,
    }
    native_agent::NativeCapabilities => row::NativeCapabilities {
        prompt, interrupt, questions, follow_up,
    }
    native_agent::NativeQuestion => row::NativeQuestion {
        id, kind, title, message, options, questions, fields,
    }
    native_agent::NativeQuestionItem => row::NativeQuestionItem {
        id, question, header, options, multi, recommended,
    }
    native_agent::NativeOption => row::NativeOption { id, label, description }
}

stored_enum! {
    asked::AskedSource => AskedSource { Scrape, Sentinel, Hook, Stream }
    session::StreamEvidence => StreamEvidence { Working, Blocked, Done, Retract }
    ids::ResourceId => ResourceId { Local { id }, Satellite { host, id } }
    native_agent::NativeIntent => NativeIntent {
        Prompt { text },
        Interrupt { turn_id },
        Answer { question_id, response },
        AnswerExact { question, response },
    }
    native_agent::NativeDisposition => NativeDisposition {
        Admitted, Queued, Completed, Refused, Unknown,
    }
}

macro_rules! wire_keys {
    ($($key:ident),+) => {$(
        impl Stored for ids::$key {
            type Row = row::$key;
            fn to_row(&self) -> Self::Row {
                row::$key(*self.as_bytes())
            }
            fn from_row(row: Self::Row) -> Self {
                Self::new(row.0).unwrap_or_else(|| unreachable!("a row's key is never all zero"))
            }
        }
    )+};
}
wire_keys!(AuthorityId, ResourceKey);

impl Stored for ids::Revision {
    type Row = u64;
    fn to_row(&self) -> u64 {
        self.get()
    }
    fn from_row(row: u64) -> Self {
        Self::new(row)
    }
}

impl Stored for ids::SatelliteHost {
    type Row = String;
    fn to_row(&self) -> String {
        self.as_str().to_owned()
    }
    fn from_row(row: String) -> Self {
        Self::new(row)
    }
}

impl Stored for native_agent::NativeSupport {
    type Row = bool;
    fn to_row(&self) -> bool {
        self.is_supported()
    }
    fn from_row(row: bool) -> Self {
        row.into()
    }
}

impl Stored for RedactedToken {
    type Row = String;
    fn to_row(&self) -> String {
        self.as_str().to_owned()
    }
    fn from_row(row: String) -> Self {
        Self::new(row)
    }
}
