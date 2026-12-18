//! `phux resource methods` (ADR-0125): the kind catalog
//! ([`phux_protocol::kinds`]) intersected with a resource's kind and the
//! negotiated features.
//!
//! Discovery grants nothing; authorization stays at dispatch.

use std::path::Path;

use phux_protocol::caps::{ServerFeatureExtSet, ServerFeatureSet};
use phux_protocol::ids::{ResourceId, ResourceKind};
use phux_protocol::kinds::{KINDS, KindSpec, MethodSpec, SUBSTRATE_METHODS, Verb, Verbs};
use serde_json::{Value, json};

use super::LookupError;
use crate::attach::connection::Connection;
use crate::selector::format_terminal_id;

/// `schema_version` of the `resource methods --json` document.
pub const METHODS_SCHEMA_VERSION: u32 = 1;

/// Why a method is not available on this resource and connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unavailable {
    /// The method, or its kind, needs a feature the server did not
    /// advertise in `HELLO_OK`.
    FeatureUnadvertised,
    /// The resource kind does not support this method.
    WrongKind,
    /// The method is reachable only over the owner Unix socket.
    Transport,
    /// The catalog allocates it, but no shipped codec or server implements
    /// it yet.
    Unimplemented,
}

impl Unavailable {
    /// The name the `--json` document uses.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FeatureUnadvertised => "feature_unadvertised",
            Self::WrongKind => "wrong_kind",
            Self::Transport => "transport",
            Self::Unimplemented => "unimplemented",
        }
    }
}

/// One catalog method, judged against one resource and connection.
#[derive(Debug, Clone, Copy)]
pub struct MethodAvailability {
    /// The catalog entry.
    pub method: &'static MethodSpec,
    /// The kind whose facet defines it; `None` for the live resource substrate.
    pub facet: Option<ResourceKind>,
    /// Why it is unavailable, or `None` when it is available.
    pub unavailable: Option<Unavailable>,
}

impl MethodAvailability {
    /// Whether the method is available.
    #[must_use]
    pub const fn available(&self) -> bool {
        self.unavailable.is_none()
    }

    /// One `methods[]` entry of the `--json` document.
    #[must_use]
    pub fn to_json(self) -> Value {
        json!({
            "name": self.method.name,
            "facet": self.facet.map_or("substrate", ResourceKind::as_str),
            "verb": verb_label(self.method.verbs()),
            "mutating": self.method.mutating(),
            "dangerous": self.method.dangerous,
            "available": self.available(),
            "reason": self.unavailable.map(Unavailable::as_str),
        })
    }
}

/// The verbs as one label, `BIND+OBSERVE` in bit order, or `none` for a
/// method no verb admits (an exemption).
fn verb_label(verbs: Verbs) -> String {
    if verbs.is_empty() {
        return "none".to_owned();
    }
    verbs.iter().map(Verb::name).collect::<Vec<_>>().join("+")
}

/// The negotiated context a method is judged in.
#[derive(Debug, Clone, Copy)]
pub struct Negotiated {
    /// The features the server advertised.
    pub features: ServerFeatureSet,
    /// The extended features from the trailing `features_ext` word (empty
    /// from a server too old to send it).
    pub features_ext: ServerFeatureExtSet,
    /// Executing peer's archived launch enforcement; never inferred from a hub.
    pub features_ext2: phux_protocol::caps::ServerFeatureExt2Set,
    /// Whether the connection is the owner Unix socket.
    pub owner_uds: bool,
}

/// Every substrate and facet method, judged for a resource of `kind`.
#[must_use]
pub fn availability(kind: ResourceKind, negotiated: Negotiated) -> Vec<MethodAvailability> {
    let substrate = SUBSTRATE_METHODS
        .iter()
        .map(|method| judged(method, None, kind, negotiated));
    let facets = KINDS.iter().flat_map(|spec| {
        spec.methods
            .iter()
            .map(move |method| judged(method, Some(spec), kind, negotiated))
    });
    substrate.chain(facets).collect()
}

fn judged(
    method: &'static MethodSpec,
    facet: Option<&'static KindSpec>,
    kind: ResourceKind,
    negotiated: Negotiated,
) -> MethodAvailability {
    MethodAvailability {
        method,
        facet: facet.map(|spec| spec.kind),
        unavailable: judge(method, facet, kind, negotiated),
    }
}

fn judge(
    method: &MethodSpec,
    facet: Option<&KindSpec>,
    kind: ResourceKind,
    negotiated: Negotiated,
) -> Option<Unavailable> {
    // Processes have only a durable organization key, never a live resource ID.
    if kind == ResourceKind::Process || facet.is_some_and(|spec| spec.kind != kind) {
        return Some(Unavailable::WrongKind);
    }
    if !method.shipped {
        return Some(Unavailable::Unimplemented);
    }
    let unadvertised = method
        .gate
        .into_iter()
        .chain(facet.and_then(|spec| spec.gate))
        .any(|gate| {
            !gate.advertised(
                negotiated.features,
                negotiated.features_ext,
                negotiated.features_ext2,
            )
        });
    if unadvertised {
        return Some(Unavailable::FeatureUnadvertised);
    }
    if method.owner_uds_only() && !negotiated.owner_uds {
        return Some(Unavailable::Transport);
    }
    None
}

/// The catalog as it applies to one resource.
#[derive(Debug, Clone)]
pub struct ResourceMethods {
    /// The resource.
    pub resource: ResourceId,
    /// Its kind.
    pub kind: ResourceKind,
    /// Every substrate and facet method, judged.
    pub methods: Vec<MethodAvailability>,
}

impl ResourceMethods {
    /// The `resource methods --json` document, shared by the CLI and MCP.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "schema_version": METHODS_SCHEMA_VERSION,
            "resource": format_terminal_id(&self.resource),
            "kind": super::kind_name(self.kind),
            "methods": self
                .methods
                .iter()
                .copied()
                .map(MethodAvailability::to_json)
                .collect::<Vec<_>>(),
        })
    }
}

/// Judge the catalog for `resource` over a fresh (owner-UDS) connection.
///
/// # Errors
///
/// [`LookupError::NotFound`] when the resource is not in the inventory, or
/// [`LookupError::Attach`] on a transport failure.
pub async fn methods(socket: &Path, resource: &ResourceId) -> Result<ResourceMethods, LookupError> {
    let mut conn = Connection::connect(socket).await?;
    let (info, _snapshot, _unreachable) = super::lookup_on(&mut conn, resource).await?;
    let (features, features_ext, features_ext2) = conn.negotiated_bootstrap().map_or_else(
        || {
            (
                ServerFeatureSet::new(),
                ServerFeatureExtSet::new(),
                phux_protocol::caps::ServerFeatureExt2Set::new(),
            )
        },
        |negotiated| {
            (
                negotiated.server_features,
                negotiated.server_features_ext,
                if resource.is_local() {
                    negotiated.server_features_ext2
                } else {
                    phux_protocol::caps::ServerFeatureExt2Set::new()
                },
            )
        },
    );
    drop(conn);
    let negotiated = Negotiated {
        features,
        features_ext,
        features_ext2,
        owner_uds: resource.is_local(),
    };
    Ok(ResourceMethods {
        resource: resource.clone(),
        kind: info.kind,
        methods: availability(info.kind, negotiated),
    })
}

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
