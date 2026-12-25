//! What a renamed file was called before.

use super::{Area, Checkout, MAX_LISTING_OUTPUT};

impl Checkout {
    /// What `path` was called before it was renamed in `area`, under the same
    /// rename settings as the status list.
    pub(super) fn renamed_from(&self, path: &str, area: Area) -> Option<String> {
        let mut args = vec!["diff", "--name-status", "-z", "--diff-filter=R"];
        if area == Area::Staged {
            args.push("--cached");
        }
        let out = self.git(&args, MAX_LISTING_OUTPUT).ok()?;
        if !out.status.success() {
            return None;
        }
        // `R100\0from\0to\0` for each.
        let text = String::from_utf8_lossy(&out.stdout);
        let mut fields = text.split('\0');
        while let (Some(_), Some(from), Some(to)) = (fields.next(), fields.next(), fields.next()) {
            if to == path {
                return Some(from.to_owned());
            }
        }
        None
    }
}
