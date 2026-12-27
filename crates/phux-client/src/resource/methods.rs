//! `phux resource methods` (ADR-0125): the kind catalog
//! ([`phux_protocol::kinds`]) intersected with a resource's kind and the
//! negotiated features.
//!
//! Discovery grants nothing; authorization stays at dispatch.

/// `schema_version` of the `resource methods --json` document.
pub const METHODS_SCHEMA_VERSION: u32 = 1;

#[cfg(test)]
mod tests {
    use phux_protocol::caps::{ServerFeature, ServerFeatureExt};
    use phux_protocol::ids::{SessionId, WindowId};
    use phux_protocol::kinds::{Carrier, FeatureGate, SERVER_METHODS};
    use phux_protocol::wire::info::{ResourceInfo, SessionSnapshot};

    use super::*;
    use crate::testkit::{ScriptSpec, serve_one};

    fn entry<'a>(doc: &'a Value, name: &str) -> &'a Value {
        doc["methods"]
            .as_array()
            .expect("methods")
            .iter()
            .find(|method| method["name"] == name)
            .unwrap_or_else(|| panic!("no {name} in {doc}"))
    }

    async fn methods_against(features: ServerFeatureSet) -> Value {
        let dir = tempfile::tempdir().expect("temp dir");
        let snapshot =
            SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(7))
                .with_resources(vec![ResourceInfo::new(
                    ResourceId::local(7),
                    WindowId::new(1),
                    80,
                    24,
                )]);
        let spec = ScriptSpec::new().server_features(features).state(snapshot);
        let (socket, server) = serve_one(dir.path(), spec);
        let report = methods(&socket, &ResourceId::local(7))
            .await
            .expect("methods");
        server.await.expect("scripted server");
        report.to_json()
    }

    #[tokio::test]
    async fn resource_methods_marks_unadvertised_features_unavailable() {
        let doc = methods_against(ServerFeatureSet::new()).await;
        assert_eq!(doc["kind"], "terminal");
        let moved = entry(&doc, "MOVE_RESOURCE");
        assert_eq!(moved["available"], false);
        assert_eq!(moved["reason"], "feature_unadvertised");
        assert_eq!(moved["mutating"], true);

        let screen = entry(&doc, "GET_SCREEN");
        assert_eq!(screen["available"], true);
        assert!(screen["reason"].is_null());
        assert_eq!(screen["mutating"], false);
        assert_eq!(screen["verb"], "OBSERVE");
        assert_eq!(screen["facet"], "terminal");

        assert_eq!(
            entry(&doc, "APPEND_RESOURCE_OUTPUT")["reason"],
            "wrong_kind"
        );
        assert_eq!(entry(&doc, "INPUT_RAW")["reason"], "unimplemented");
        assert_eq!(entry(&doc, "GET_STATE")["facet"], "substrate");

        let advertised =
            methods_against(ServerFeatureSet::with(&[ServerFeature::MoveResource])).await;
        assert_eq!(entry(&advertised, "MOVE_RESOURCE")["available"], true);
    }

    #[test]
    fn a_process_has_no_live_resource_methods_even_with_all_features() {
        let negotiated = Negotiated {
            features: ServerFeatureSet::with(ServerFeature::ALL),
            features_ext: ServerFeatureExtSet::with(ServerFeatureExt::ALL),
            features_ext2: phux_protocol::caps::ServerFeatureExt2Set::all(),
            owner_uds: true,
        };
        let listed = availability(ResourceKind::Process, negotiated);
        assert_eq!(
            listed.len(),
            availability(ResourceKind::Terminal, negotiated).len()
        );
        for entry in listed {
            assert_eq!(
                entry.unavailable,
                Some(Unavailable::WrongKind),
                "{}",
                entry.method.name
            );
        }
    }

    /// A host-addressed method, even one a kind's app serves, is not a
    /// method of any resource: a surface's list has no `MIRROR`.
    #[test]
    fn a_surface_lists_no_host_addressed_mirror() {
        let negotiated = Negotiated {
            features: ServerFeatureSet::with(ServerFeature::ALL),
            features_ext: ServerFeatureExtSet::new(),
            features_ext2: phux_protocol::caps::ServerFeatureExt2Set::new(),
            owner_uds: true,
        };
        let listed = availability(ResourceKind::PixelSurface, negotiated);
        assert!(!listed.is_empty());
        for name in ["MIRROR", "MIRROR_PROVIDE"] {
            assert!(
                listed.iter().all(|entry| entry.method.name != name),
                "{name} listed as a surface method"
            );
        }
    }

    /// A `features_ext` gate is never read as advertised from the `features`
    /// word, even when every word-0 bit is set; it is read from its own word.
    #[test]
    fn an_extended_feature_gate_is_read_from_its_own_word() {
        let template = SERVER_METHODS
            .iter()
            .find(|method| method.name == "LIST_DIRECTORY")
            .expect("LIST_DIRECTORY");
        let extended = MethodSpec {
            name: "SYNTHETIC_EXT",
            carrier: Carrier::Frame(0xfe),
            gate: Some(FeatureGate::FeaturesExt {
                mask: ServerFeatureExt::PathQuery.mask(),
                wire_name: "SYNTHETIC_EXT",
            }),
            ..*template
        };
        let everything = Negotiated {
            features: ServerFeatureSet::with(ServerFeature::ALL),
            features_ext: ServerFeatureExtSet::new(),
            features_ext2: phux_protocol::caps::ServerFeatureExt2Set::new(),
            owner_uds: true,
        };
        assert_eq!(
            judge(template, None, ResourceKind::Terminal, everything),
            None
        );
        assert_eq!(
            judge(&extended, None, ResourceKind::Terminal, everything),
            Some(Unavailable::FeatureUnadvertised)
        );
        let with_ext = Negotiated {
            features_ext: ServerFeatureExtSet::with(&[ServerFeatureExt::PathQuery]),
            ..everything
        };
        assert_eq!(
            judge(&extended, None, ResourceKind::Terminal, with_ext),
            None
        );
    }

    #[test]
    fn host_operations_never_appear_as_resource_methods() {
        let negotiated = Negotiated {
            features: ServerFeatureSet::with(ServerFeature::ALL),
            features_ext: ServerFeatureExtSet::with(ServerFeatureExt::ALL),
            features_ext2: phux_protocol::caps::ServerFeatureExt2Set::all(),
            owner_uds: true,
        };
        for kind in [ResourceKind::Terminal, ResourceKind::AgentSession] {
            let methods = availability(kind, negotiated);
            assert!(!methods.iter().any(|entry| entry.method.name == "GET_FILE"));
            let checkout = methods
                .iter()
                .find(|entry| entry.method.name == "CHECKOUT")
                .expect("CHECKOUT");
            assert_eq!(checkout.facet, Some(ResourceKind::Terminal));
            assert_eq!(
                checkout.unavailable,
                if kind == ResourceKind::Terminal {
                    None
                } else {
                    Some(Unavailable::WrongKind)
                }
            );
        }
    }
}
