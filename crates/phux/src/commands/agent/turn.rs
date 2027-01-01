//! What a turn of an agent is reported with, whichever server it is on.

pub(crate) use super::prompt::{
    FailureVerb, failure_details as refusal_of, no_gate, report as report_prompt,
};
pub(crate) use super::send_keys::{identity_mismatch, report_delivered};
pub(crate) use super::wait::{
    departed, no_record, report as report_wait, report_any_agent, resolve_until,
};
