//! Native launch is an explicit authenticated transaction, not shell typing.

use phux_plugin::LaunchableIntegration;

pub(super) fn availability(item: &LaunchableIntegration) -> Option<String> {
    item.native.as_ref()?;
    if !item.missing_executables.is_empty() {
        return Some(format!(
            "Missing executing-host executable(s): {}",
            item.missing_executables.join(", ")
        ));
    }
    None
}
