//! What a client asks about a terminal's folder and about the host. The servers
//! of both protocols answer it from here, with the same JSON and the same limits.
//! Who may ask is for each of them to decide first.

pub(crate) mod agents;
pub(crate) mod branch;
pub(crate) mod checkout;
pub(crate) mod file;
pub(crate) mod privacy;
pub(crate) mod screen;
