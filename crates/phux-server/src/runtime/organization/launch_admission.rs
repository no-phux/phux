//! Archived intent is inert until a current host template or an exact owner decision admits it.

#[cfg(test)]
use raw::{INHERITED_ENV_COUNT_FIELD, INHERITED_ENV_SHA256_FIELD, launch_from_execution};

mod integration;
mod raw;

#[cfg(test)]
mod tests;
