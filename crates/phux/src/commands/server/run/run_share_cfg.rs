//! The share half of the cached config read.

use std::path::Path;

use super::{ShareConfigRead, ShareViewCache, read_share_config};

pub(super) fn read_share_cfg(
    cache: &std::sync::Mutex<ShareViewCache<ShareConfigRead>>,
    path: &Path,
) -> Result<phux_config::ShareCfg, String> {
    read_share_config(cache, path).map(|(share, _satellites)| share)
}
