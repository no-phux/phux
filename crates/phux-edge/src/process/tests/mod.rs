//! The server's end of both sockets is the test's.

mod edge;
mod hands;
mod log;
mod seen;
mod start;
mod words;

use std::error::Error;
use std::time::Duration;

/// Longer than anything here takes on a busy machine.
const SOON: Duration = Duration::from_secs(30);

type Tested<T = ()> = Result<T, Box<dyn Error>>;
