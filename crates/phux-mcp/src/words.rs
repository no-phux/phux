//! How this adapter tells `phux` its command line.

/// The only argument: the words are a JSON list, one line on standard input.
/// Everybody can read the arguments of a process, and one of them may not be
/// long.
pub const ON_STDIN: &str = "words-on-stdin";

/// The most bytes that the line may have.
pub const LIMIT: u64 = 16 * 1024 * 1024;
