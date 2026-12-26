//! What `phux agent start` was asked, and the line it types for that.

#[cfg(feature = "line2")]
use super::{Plan, Refusal, shell_line, shell_line_refusal};

/// One `agent start` invocation, as parsed.
#[derive(Debug)]
pub(crate) struct StartRequest<'a> {
    pub(crate) name: &'a str,
    pub(crate) kind: &'a str,
    pub(crate) target: &'a str,
    pub(crate) integration: Option<&'a str>,
    pub(crate) timeout: Option<u64>,
    pub(crate) no_wait: bool,
    pub(crate) force: bool,
    pub(crate) json: bool,
    pub(crate) args: &'a [String],
}

#[cfg(feature = "line2")]
impl Plan {
    /// The line that starts it, without a credential of its own.
    pub(crate) fn line(&self) -> Result<String, Refusal> {
        shell_line(&self.argv, &self.env)
            .map_err(|err| shell_line_refusal(&self.integration_id, &err))
    }
}
