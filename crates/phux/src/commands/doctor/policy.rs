//! What the machine policy says, and what it does to the hints of the others.

use phux_config::machine_policy::{MachinePolicy, REMEDY};

use super::Check;
use crate::commands::policy;

/// Who manages this machine and what its policy turns off; no row when no
/// policy is set.
pub(super) fn check_machine_policy(policy: &MachinePolicy) -> Option<Check> {
    let summary = policy::summary(policy)?;
    Some(if policy.untrusted() {
        Check::warn("machine-policy", summary, REMEDY)
    } else {
        Check::pass("machine-policy", summary)
    })
}

/// A hint whose command the machine policy refuses names the refusal and
/// who to ask instead.
pub(super) fn respect_policy(checks: &mut [Check], policy: &MachinePolicy) {
    for check in checks {
        if let Some(refusal) = check
            .hint
            .as_deref()
            .and_then(|hint| policy::refuses(policy, hint))
        {
            check.hint = Some(format!("{refusal}; {REMEDY}"));
        }
    }
}
