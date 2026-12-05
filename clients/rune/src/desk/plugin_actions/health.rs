//! Read-only native support facts; these never confer invocation authority.
use crate::desk::Desk;
use phux_client_runtime::control::Status;
use phux_plugin::wire::Capability;

impl Desk {
    pub(crate) fn extension_local_package_available(&self) -> bool {
        self.connection.action_transport == Some("uds")
            && self
                .machines
                .current
                .as_deref()
                .is_none_or(|route| route == "local")
            && self.keyboard().is_some_and(|(id, _)| id.host().is_none())
    }

    pub(crate) fn extension_effect_capabilities(&self) -> Vec<Capability> {
        if self.native.is_some() || self.phone.is_some() {
            return Vec::new();
        }
        let (attached, paths, paste) =
            self.connection
                .client
                .as_ref()
                .map_or((false, false, false), |client| {
                    client.with_control(|c| {
                        let attached = c.status() == Status::Attached
                            && c.connection_epoch() == self.connection.epoch;
                        let paths = c.server().is_some_and(|server| {
                            phux_protocol::kinds::method_named("PATH_QUERY").is_some_and(|method| {
                                method.advertised(
                                    server.features,
                                    server.features_ext,
                                    server.features_ext2,
                                )
                            })
                        });
                        let paste = c.server().is_some_and(|server| {
                            server.has(phux_protocol::caps::ServerFeature::AcknowledgedInput)
                        });
                        (attached, paths, paste)
                    })
                });
        super::session::SUPPORTED
            .iter()
            .copied()
            .filter(|capability| match capability {
                Capability::ClientPick | Capability::ClientInput | Capability::ClientNotify => true,
                Capability::PathsRead => attached && paths,
                Capability::PanesPaste => {
                    attached && paste && self.keyboard().is_some_and(|(id, _)| id.host().is_none())
                }
                Capability::PanesOpen => attached && self.extension_local_package_available(),
                _ => attached,
            })
            .collect()
    }
}
