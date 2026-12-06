//! Invocation execution ownership survives presentation close. Host birth is
//! immutable; mutable organization evidence can only refuse cleanup or prove end.
use super::{Birth, Creation, ExecutionOwnership, Scope};
use crate::desk::Desk;
use phux_client_runtime::{
    Client,
    control::{ControlPlane, mint_operation},
};
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, ExecState, TerminateMode};

impl Desk {
    pub(super) fn poll_plugin_executions(&self, d: &mut super::Dialogue) {
        if !self.plugin_cleanup_current(&d.scope) {
            return;
        }
        let Some(client) = d.scope.client.upgrade() else {
            return;
        };
        poll(&d.scope, &mut d.creations, &client, false);
    }

    pub(super) fn plugin_termination_result(
        &mut self,
        client: &Client,
        request: u32,
        result: &CommandResult,
    ) -> bool {
        if let Some(d) = self.plugins.dialogue.as_mut()
            && owns(&d.scope, client)
            && settle(&mut d.creations, request, result)
        {
            return true;
        }
        self.plugins
            .retiring
            .iter_mut()
            .any(|r| owns(&r.scope, client) && settle(&mut r.creations, request, result))
    }
}

pub(super) fn withdraw(creations: &mut [Creation], resource: &phux_protocol::ids::ResourceId) {
    for create in creations {
        if create
            .birth
            .as_ref()
            .is_some_and(|birth| birth.target.resource == *resource)
            && create.ownership == ExecutionOwnership::Invocation
        {
            create.ownership = ExecutionOwnership::Withdrawn;
        }
    }
}

pub(super) fn poll(scope: &Scope, creations: &mut Vec<Creation>, client: &Client, retiring: bool) {
    creations.retain_mut(|create| {
        if create.ownership == ExecutionOwnership::Persistent {
            return !retiring;
        }
        let Some(birth) = create.birth.clone() else {
            return true;
        };
        client.with_control(|control| {
            if !super::ownership::cleanup_control_current(scope, control) {
                return true;
            }
            if ended(control, create, &birth) {
                return false;
            }
            if retiring && create.ownership == ExecutionOwnership::Invocation {
                create.ownership = ExecutionOwnership::Withdrawn;
            }
            if create.ownership == ExecutionOwnership::Withdrawn
                && adopted(control, scope, create, &birth)
            {
                create.ownership = ExecutionOwnership::Relinquished;
            }
            if may_terminate(control, scope, create, &birth) {
                let operation = mint_operation();
                let request = control.send_command(Command::ResourceTerminate {
                    operation,
                    target: birth.target,
                    mode: TerminateMode::Force,
                });
                create.termination = Some((request, operation));
            }
            true
        })
    });
}

fn ended(control: &ControlPlane, create: &mut Creation, birth: &Birth) -> bool {
    let Some(record) = control.organization().resource(&birth.resource) else {
        // A birth reply can precede its organization publication. Absence before
        // ever observing this exact activation is not execution-end evidence.
        return create.observed;
    };
    let Some(activation) = record.activation else {
        return false;
    };
    if activation.id != birth.target.activation || activation.instance != birth.target.instance {
        return false;
    }
    create.observed = true;
    !activation.persistence_pending
        && matches!(activation.state, ExecState::Completed | ExecState::Failed)
}

fn may_terminate(control: &ControlPlane, scope: &Scope, create: &Creation, birth: &Birth) -> bool {
    if !create.observed
        || create.ownership != ExecutionOwnership::Withdrawn
        || create.uncertain
        || create.termination.is_some()
    {
        return false;
    }
    current_execution(control, scope, birth) && unplaced(control, scope, birth)
}

pub(super) fn current_execution(control: &ControlPlane, scope: &Scope, birth: &Birth) -> bool {
    let Some(record) = control.organization().resource(&birth.resource) else {
        return false;
    };
    if record.session != scope.session || record.live.as_ref() != Some(&birth.target.resource) {
        return false;
    }
    let Some(activation) = record.activation else {
        return false;
    };
    if activation.id != birth.target.activation || activation.instance != birth.target.instance {
        return false;
    }
    matches!(activation.state, ExecState::Starting | ExecState::Running)
}

fn unplaced(control: &ControlPlane, scope: &Scope, birth: &Birth) -> bool {
    let Some((key, _, doc, _)) = control.organization().arrangement_document(&scope.session) else {
        return false;
    };
    // Another arrangement or any user-adopted position is not ours to terminate.
    key == scope.arrangement && doc.group_of(&birth.target.resource).is_none()
}

fn adopted(control: &ControlPlane, scope: &Scope, create: &Creation, birth: &Birth) -> bool {
    if control
        .organization()
        .resource(&birth.resource)
        .is_some_and(|record| record.session != scope.session)
    {
        return true;
    }
    let Some((key, _, doc, _)) = control.organization().arrangement_document(&scope.session) else {
        return false;
    };
    if key != scope.arrangement {
        return true;
    }
    let Some(group) = doc.group_of(&birth.target.resource) else {
        return false;
    };
    let current = super::capture_target_in_session(
        control,
        Some(&birth.target.resource),
        Some(doc.groups[group].id),
        scope.target.session_handle,
    );
    !create
        .placement
        .as_ref()
        .is_some_and(|expected| super::ownership::same_placement(expected, &current))
}

pub(super) fn settle(creations: &mut [Creation], request: u32, result: &CommandResult) -> bool {
    let Some(create) = creations
        .iter_mut()
        .find(|c| c.termination.is_some_and(|(id, _)| id == request))
    else {
        return false;
    };
    let committed = matches!(result, CommandResult::OkWith(CommandValue::Committed(receipt)) if Some(receipt.operation) == create.termination.map(|(_, operation)| operation));
    if !committed {
        create.uncertain = true;
    }
    // Even a committed termination request is not proof the execution ended.
    // Keep its endpoint and original target until the host observation proves it.
    true
}

pub(super) fn pane_birth_current(
    d: &super::Dialogue,
    pane: &super::OwnedPane,
    control: &ControlPlane,
) -> bool {
    let birth = d.creations.iter().find_map(|c| {
        c.birth
            .as_ref()
            .filter(|birth| birth.target.resource == pane.resource)
    });
    birth.map_or_else(
        || d.session.is_none(),
        |birth| current_execution(control, &d.scope, birth),
    )
}

fn owns(scope: &Scope, client: &Client) -> bool {
    scope
        .client
        .upgrade()
        .is_some_and(|owner| std::ptr::eq(owner.as_ref(), client))
}
