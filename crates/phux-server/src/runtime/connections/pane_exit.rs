//! The pane exit lifecycle: the exit watcher, retention and reaping, cascading
//! closes to children, and the `RESOURCE_CLOSED` broadcast.

#[cfg(test)]
mod cascade_close_tests;

#[cfg(test)]
mod natural_close_tests;
