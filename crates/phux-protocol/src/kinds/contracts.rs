//! What each 1.x kind may say in its bootstrap stream and in `SPAWN_RESOURCE`
//! (`docs/protocol.md#commands-events-resources`).

use crate::caps::BootstrapCodec;
use crate::ids::ResourceKind;
use crate::wire::field::spawn_terminal as field;
use crate::wire::frame::typed_document::MAX_CONTENT_TYPE_BYTES;
use crate::wire::frame::{MAX_RESOURCE_NATIVE_ID_BYTES, MAX_RESOURCE_PROVIDER_BYTES};

/// How a kind's live output reaches a viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Delivery {
    /// As the profile says that the connection chose for its terminals. Only
    /// this one has a size in cells.
    Profile,
    /// Records, which go on after the last one a viewer has.
    Log,
    /// Each message is a whole newer document; the newest wins.
    WholeDocument,
}

/// A kind's bootstrap stream.
#[derive(Debug, Clone, Copy)]
pub struct StreamContract {
    /// The tags of the codecs it streams in. Each belongs to one kind.
    pub codecs: &'static [u8],
    /// How its live output is delivered.
    pub delivery: Delivery,
}

/// What a kind's `SPAWN_RESOURCE` may say.
#[derive(Debug, Clone, Copy)]
pub struct SpawnContract {
    /// Whether it is shown for a parent. Then it names that and its
    /// `provider`, and may name a `native_id`. Any other names none of them.
    pub is_projection: bool,
    /// The longest `provider`.
    pub max_provider_bytes: usize,
    /// Whether its `provider` is a content type.
    pub provider_is_content_type: bool,
    /// Further fields it refuses, in the order they are looked at.
    pub forbidden: &'static [u32],
}

/// One resource kind.
#[derive(Debug, Clone, Copy)]
pub struct KindSpec {
    /// The kind.
    pub kind: ResourceKind,
    /// Its name ([`ResourceKind::as_str`]).
    pub key: &'static str,
    /// Whether it can be in a tab ([`ResourceKind::can_occupy_leaf`]).
    pub leaf: bool,
    /// Its bootstrap stream, if it has one.
    pub stream: Option<StreamContract>,
    /// What its spawn may say.
    pub spawn: SpawnContract,
}

/// The longest `provider` of any kind: what the decoder takes before it knows
/// the kind.
pub(crate) const MAX_SPAWN_PROVIDER_BYTES: usize =
    if MAX_CONTENT_TYPE_BYTES > MAX_RESOURCE_PROVIDER_BYTES {
        MAX_CONTENT_TYPE_BYTES
    } else {
        MAX_RESOURCE_PROVIDER_BYTES
    };
/// The longest `native_id`.
pub(crate) const MAX_SPAWN_NATIVE_ID_BYTES: usize = MAX_RESOURCE_NATIVE_ID_BYTES;

/// Whoever shows a projection runs it, so phux launches nothing. An agent's
/// session controls nothing either, which is the last.
const NOT_OF_AN_AGENT_SESSION: &[u32] = &[
    field::COMMAND,
    field::CWD,
    field::ENV,
    field::TERM,
    field::OWNER_TERMINAL,
    field::INITIAL_SIZE,
    field::RETAIN_SECS,
    field::CONTROL,
];
const NOT_OF_A_DOCUMENT: &[u32] = NOT_OF_AN_AGENT_SESSION.split_at(7).0;

const fn projection(forbidden: &'static [u32]) -> SpawnContract {
    SpawnContract {
        is_projection: true,
        max_provider_bytes: MAX_RESOURCE_PROVIDER_BYTES,
        provider_is_content_type: false,
        forbidden,
    }
}

const fn root(forbidden: &'static [u32]) -> SpawnContract {
    SpawnContract {
        is_projection: false,
        ..projection(forbidden)
    }
}

const fn document(
    kind: ResourceKind,
    key: &'static str,
    codecs: &'static [u8],
    spawn: SpawnContract,
) -> KindSpec {
    KindSpec {
        kind,
        key,
        leaf: true,
        stream: Some(StreamContract {
            codecs,
            delivery: Delivery::WholeDocument,
        }),
        spawn,
    }
}

/// Every resource kind this build serves, in wire-tag order.
pub static KINDS: [KindSpec; 6] = [
    KindSpec {
        kind: ResourceKind::Terminal,
        key: "terminal",
        leaf: true,
        stream: Some(StreamContract {
            codecs: &[
                BootstrapCodec::SYNTHESIZED_VT_V1_TAG,
                BootstrapCodec::NATIVE_TAG,
            ],
            delivery: Delivery::Profile,
        }),
        spawn: root(&[field::CONTROL]),
    },
    KindSpec {
        kind: ResourceKind::AgentSession,
        key: "agent_session",
        leaf: false,
        stream: Some(StreamContract {
            codecs: &[BootstrapCodec::AGENT_EVENTS_JSONL_V1_TAG],
            delivery: Delivery::Log,
        }),
        spawn: projection(NOT_OF_AN_AGENT_SESSION),
    },
    document(
        ResourceKind::AccessibilityTree,
        "accessibility_tree",
        &[BootstrapCodec::ACCESSIBILITY_TREE_JSON_V1_TAG],
        projection(NOT_OF_A_DOCUMENT),
    ),
    document(
        ResourceKind::PixelSurface,
        "pixel_surface",
        &[BootstrapCodec::PIXEL_SURFACE_PNG_V1_TAG],
        projection(NOT_OF_A_DOCUMENT),
    ),
    document(
        ResourceKind::Document,
        "document",
        &[BootstrapCodec::DOCUMENT_TYPED_V1_TAG],
        SpawnContract {
            max_provider_bytes: MAX_CONTENT_TYPE_BYTES,
            provider_is_content_type: true,
            ..projection(NOT_OF_A_DOCUMENT)
        },
    ),
    KindSpec {
        kind: ResourceKind::Process,
        key: "process",
        leaf: false,
        stream: None,
        // Only `RESOURCE_CREATE` makes one, so the kind itself is refused.
        spawn: root(&[field::KIND]),
    },
];

/// What there is to know about `kind`, or `None` for one this build does not
/// serve.
#[must_use]
#[inline]
pub const fn kind_spec(kind: ResourceKind) -> Option<&'static KindSpec> {
    let tag = kind.as_wire() as usize;
    if matches!(kind, ResourceKind::Unknown { .. }) || tag >= KINDS.len() {
        return None;
    }
    Some(&KINDS[tag])
}

/// The kind that streams codec `tag`, or `None` for a codec this build does
/// not know.
#[must_use]
#[inline]
pub const fn codec_kind(tag: u8) -> Option<&'static KindSpec> {
    let mut at = 0;
    while at < KINDS.len() {
        if let Some(stream) = &KINDS[at].stream {
            let mut codec = 0;
            while codec < stream.codecs.len() {
                if stream.codecs[codec] == tag {
                    return Some(&KINDS[at]);
                }
                codec += 1;
            }
        }
        at += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{KINDS, codec_kind, kind_spec};
    use crate::caps::{BootstrapCodec, BootstrapStreamProfile, EngineCodec};
    use crate::ids::ResourceKind;

    #[test]
    fn every_kind_is_at_its_tag_and_has_its_name() {
        for spec in &KINDS {
            assert!(core::ptr::eq(kind_spec(spec.kind).unwrap(), spec));
        }
        let names: Vec<_> = KINDS.iter().map(|spec| spec.kind.as_str()).collect();
        assert_eq!(
            names,
            [
                "terminal",
                "agent_session",
                "accessibility_tree",
                "pixel_surface",
                "document",
                "process"
            ]
        );
        assert!(kind_spec(ResourceKind::Unknown { tag: 0 }).is_none());
        assert_eq!(ResourceKind::Unknown { tag: 9 }.as_str(), "unknown");
        assert_eq!(ResourceKind::Unknown { tag: 9 }.to_string(), "unknown(9)");
    }

    #[test]
    fn a_codec_tag_is_of_one_kind_and_names_its_variant() {
        let mut seen = Vec::new();
        for spec in &KINDS {
            for &tag in spec.stream.iter().flat_map(|stream| stream.codecs) {
                assert!(!seen.contains(&tag), "codec tag {tag} is of two kinds");
                seen.push(tag);
                assert!(core::ptr::eq(codec_kind(tag).unwrap(), spec));
                if tag != BootstrapCodec::NATIVE_TAG {
                    let codec = BootstrapCodec::from_tag(tag);
                    assert_eq!(codec.tag(), tag);
                    assert!(!matches!(codec, BootstrapCodec::Unknown { .. }));
                }
            }
        }
        for tag in [2, 200] {
            assert!(codec_kind(tag).is_none());
            assert_eq!(
                BootstrapCodec::from_tag(tag),
                BootstrapCodec::Unknown { tag }
            );
        }
    }

    #[test]
    fn every_stream_names_the_kind_it_is_of() {
        use BootstrapStreamProfile as Stream;
        let codec = EngineCodec::LibghosttySnapshotV1;
        for (stream, kind) in [
            (Stream::NativeState { codec }, ResourceKind::Terminal),
            (Stream::SynthesizedVtRaw, ResourceKind::Terminal),
            (Stream::SynthesizedVtStateSync, ResourceKind::Terminal),
        ] {
            assert_eq!(stream.kind(), Some(kind));
            assert_eq!(Stream::for_kind_codec(stream.codec(), None), None);
        }
        for (stream, kind) in [
            (Stream::AgentEventsJsonlV1, ResourceKind::AgentSession),
            (
                Stream::AgentEventsJsonlResumeV1 { after_seq: 3 },
                ResourceKind::AgentSession,
            ),
            (
                Stream::AccessibilityTreeJsonV1,
                ResourceKind::AccessibilityTree,
            ),
            (Stream::PixelSurfacePngV1, ResourceKind::PixelSurface),
            (Stream::DocumentTypedV1, ResourceKind::Document),
        ] {
            assert_eq!(stream.kind(), Some(kind));
            let after = stream.resume_after_seq();
            assert_eq!(Stream::for_kind_codec(stream.codec(), after), Some(stream));
        }
        assert_eq!(Stream::Unknown { codec_tag: 9 }.kind(), None);
        // Only a log goes on after a record.
        let document = BootstrapCodec::DocumentTypedV1;
        assert_eq!(Stream::for_kind_codec(document, Some(1)), None);
    }
}
