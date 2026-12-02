//! The organization surface of a runtime client: the replica and the typed
//! organization commands, serialized by the control owner. Each call
//! delegates to the matching [`crate::control::ControlPlane`] method;
//! outcomes arrive as [`crate::control::Event::OrganizationOperation`].

use phux_client_core::layout::ArrangementDoc;
use phux_client_core::org_ops::SubmitError;
use phux_protocol::ids::{ArrangementKey, OperationId, ResourceKey, SessionKey};

use super::Client;
use crate::control::{ArrangementSubmitError, ControlPlane, IntakeView, OrganizationReplica};

impl Client {
    /// A copy of the organization replica.
    #[must_use]
    pub fn organization(&self) -> OrganizationReplica {
        self.inner.with(|control| control.organization().clone())
    }

    /// The owner-local Intake, distinct from attention notifications.
    #[must_use]
    pub fn intake(&self) -> IntakeView {
        self.inner
            .with(|control| control.organization().intake_view())
    }

    /// Reseed the replica; `None` without `ORGANIZATION`.
    #[must_use]
    pub fn refresh_organization(&self) -> Option<u32> {
        self.inner.with(ControlPlane::refresh_organization)
    }

    /// Read one arrangement into the replica; `None` without
    /// `ORGANIZATION`.
    #[must_use]
    pub fn fetch_arrangement(&self, arrangement: ArrangementKey) -> Option<u32> {
        self.inner
            .with(|control| control.fetch_arrangement(arrangement))
    }

    /// Kill a whole session server-side; see [`ControlPlane::kill_session`].
    ///
    /// # Errors
    ///
    /// [`SubmitError`].
    pub fn kill_session(&self, session: SessionKey) -> Result<OperationId, SubmitError> {
        self.inner.with(|control| control.kill_session(session))
    }

    /// Rename a session.
    ///
    /// # Errors
    ///
    /// [`SubmitError`].
    pub fn rename_session(
        &self,
        session: SessionKey,
        name: &str,
    ) -> Result<OperationId, SubmitError> {
        self.inner
            .with(|control| control.rename_session(session, name))
    }

    /// Move one resource into `to`.
    ///
    /// # Errors
    ///
    /// [`SubmitError`].
    pub fn move_resource(
        &self,
        resource: ResourceKey,
        to: SessionKey,
    ) -> Result<OperationId, SubmitError> {
        self.inner
            .with(|control| control.move_resource(resource, to))
    }

    /// Move many resources into `to`, one atomic batch per chunk.
    ///
    /// # Errors
    ///
    /// [`SubmitError`].
    pub fn move_resources(
        &self,
        resources: &[ResourceKey],
        to: SessionKey,
    ) -> Result<Vec<OperationId>, SubmitError> {
        self.inner
            .with(|control| control.move_resources(resources, to))
    }

    /// Relaunch an inactive resource.
    ///
    /// # Errors
    ///
    /// [`SubmitError`].
    pub fn relaunch_resource(&self, resource: ResourceKey) -> Result<OperationId, SubmitError> {
        self.inner
            .with(|control| control.relaunch_resource(resource))
    }

    /// Lock (`locked`) or unlock one tab of `session`'s arrangement.
    ///
    /// # Errors
    ///
    /// [`SubmitError`].
    pub fn lock_group(
        &self,
        session: SessionKey,
        group: [u8; 16],
        locked: bool,
    ) -> Result<OperationId, SubmitError> {
        self.inner
            .with(|control| control.lock_group(session, group, locked))
    }

    /// Whether the connected server keeps slot tabs a write carries.
    #[must_use]
    pub fn slot_tabs_supported(&self) -> bool {
        self.inner.with(|control| control.slot_tabs_supported())
    }

    /// Replace a session's arrangement with a handle-space document.
    ///
    /// # Errors
    ///
    /// [`ArrangementSubmitError`].
    pub fn replace_arrangement(
        &self,
        session: SessionKey,
        document: &ArrangementDoc,
    ) -> Result<OperationId, ArrangementSubmitError> {
        self.inner
            .with(|control| control.replace_arrangement(session, document))
    }
}
