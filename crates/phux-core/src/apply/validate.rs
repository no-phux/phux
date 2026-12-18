//! What a new resource must satisfy before it is created.

use super::{LaunchMode, LaunchSpec, NewResource, Refusal, ResourceKind, Tx, check_name};

/// Check both fresh and persisted launch instructions before execution.
pub(super) fn validate_launch(kind: ResourceKind, launch: &LaunchSpec) -> Result<(), Refusal> {
    if launch.kind() != kind {
        return Err(Refusal::invalid(
            "launch",
            "launch spec is for another kind",
        ));
    }
    if let LaunchSpec::Process(process) = launch
        && process.argv.first().is_none_or(String::is_empty)
    {
        return Err(Refusal::invalid(
            "argv",
            "a process needs an explicit program",
        ));
    }
    Ok(())
}

impl Tx<'_> {
    pub(super) fn validate_new_resource(&self, spec: &NewResource) -> Result<(), Refusal> {
        if let Some(name) = &spec.name {
            check_name("name", name)?;
        }
        match &spec.launch {
            Some(launch) => validate_launch(spec.kind, launch)?,
            None if matches!(spec.kind, ResourceKind::Terminal | ResourceKind::Process) => {
                return Err(Refusal::invalid(
                    "launch",
                    format!("a {} needs a launch spec", spec.kind),
                ));
            }
            None if spec.launch_mode == LaunchMode::Deferred => {
                return Err(Refusal::invalid(
                    "launch_mode",
                    "a deferred launch needs a launch spec",
                ));
            }
            None => {}
        }
        if spec.kind == ResourceKind::Process && spec.parent.is_some() {
            return Err(Refusal::invalid("parent", "a process is a root resource"));
        }
        let parent_kind = match spec.parent {
            Some(p) => Some(
                self.resource(p)
                    .ok_or_else(|| Refusal::invalid("parent", "unknown resource"))?
                    .kind,
            ),
            None => None,
        };
        // Only the structure is checked here: a kind that binds to a parent
        // has one that exists and can supervise a producer. Whether that
        // parent is fit is its app's check at spawn.
        if spec.kind.requires_parent() {
            match parent_kind {
                None => {
                    return Err(Refusal::invalid(
                        "parent",
                        format!("{} needs a parent", spec.kind),
                    ));
                }
                Some(kind) if !kind.can_parent() => {
                    return Err(Refusal::invalid(
                        "parent",
                        format!("{kind} cannot supervise a producer"),
                    ));
                }
                Some(_) => {}
            }
        }
        Ok(())
    }
}
