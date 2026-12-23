//! The refusals of `phux preview-upgrade`.

/// `phux preview-upgrade` found no records of a phux 1.x. Exit 1.
pub const NO_STORE: &str = "no_store";
/// There is no room for the copies `phux preview-upgrade` works on. Exit 1.
pub const NO_SPACE: &str = "no_space";
/// The records changed each time `phux preview-upgrade` copied them. Exit 1.
pub const STORE_CHANGING: &str = "store_changing";
/// `phux preview-upgrade` can't read the records it found. Exit 1.
pub const STORE_DAMAGED: &str = "store_damaged";
