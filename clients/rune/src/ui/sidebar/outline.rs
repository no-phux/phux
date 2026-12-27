//! The sidebar as its view nests it. Everything the window knows becomes
//! flat facts for the shared outline engine: each machine (this one, a hub's
//! satellites, every registered machine), each session on it, and each row
//! (a tab, or a resource no tab holds). The engine nests, filters, orders and
//! folds them as `[sidebar.views]` says; this draws what it returns. There is
//! one path for every machine, so another machine's sessions are ordinary
//! groups that fold like any other.

mod drawn;
mod model;
pub(crate) use drawn::session_fold;
pub(in crate::ui) use model::{Listing, Model, Source, Unit};
