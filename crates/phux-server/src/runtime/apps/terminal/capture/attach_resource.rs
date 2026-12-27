//! `ATTACH_RESOURCE` session state, generation setup, output pump and
//! bootstrap completion.

#[cfg(test)]
use tokio_util::sync::CancellationToken;

#[cfg(test)]
#[path = "attach_capture_tests.rs"]
mod capture_tests;
#[cfg(test)]
#[path = "attach_resource_tests.rs"]
mod tests;
