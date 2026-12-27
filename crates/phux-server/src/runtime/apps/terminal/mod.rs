//! The Terminal app's host side: session attach and the input lane, over the
//! engine in `phux-terminal`.

pub(crate) mod agent_state;
mod app;
pub(crate) mod attach;
pub(crate) mod capture;
pub(crate) mod checkout;
mod engine;
pub(crate) mod history;
pub(crate) mod input_lane;
pub(crate) mod launch;
pub(crate) mod notify_mode;
mod occupant;
pub(crate) mod parent;
pub(crate) mod program_note;
pub(crate) mod program_resume;
pub(crate) mod program_status;
pub(crate) mod resume;
pub(crate) mod scrollback;
pub(crate) mod standing;
#[cfg(test)]
pub(crate) mod test_support;
pub(crate) mod upload;
pub(crate) mod voice;
