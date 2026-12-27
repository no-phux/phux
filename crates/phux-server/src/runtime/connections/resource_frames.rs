//! Connection admission and routing for reply-less resource frames. Apps see
//! only their own local resources; absent and satellite ids stay in the host.

mod clipboard_read;
mod input;
mod relay;
mod terminal;
#[cfg(test)]
mod tests;
