//! The refusal of what the machine policy turns off.

use phux_config::machine_policy::{Feature, MachinePolicy, REMEDY};

use crate::commands::json_err::{CliError, codes};

/// The refusal for a command that would turn `feature` on, when the
/// machine policy locks it.
#[must_use]
pub fn locked(feature: Feature) -> Option<CliError> {
    refusal(&MachinePolicy::read(), feature)
}

#[must_use]
pub fn refusal(policy: &MachinePolicy, feature: Feature) -> Option<CliError> {
    policy
        .refusal(feature)
        .map(|message| CliError::new(codes::PERMISSION_DENIED, message, REMEDY))
}
