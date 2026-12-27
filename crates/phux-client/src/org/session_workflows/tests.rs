use super::*;
use crate::org::mint_operation;
use crate::testkit::{OrgFixture, ScriptSpec, serve_one};
use phux_protocol::caps::{
    ServerFeatureExt, ServerFeatureExt2, ServerFeatureExt2Set, ServerFeatureExtSet,
};
use phux_protocol::wire::frame::{CommandResult, FrameKind, Refusal};

fn spec(fixture: OrgFixture, ensure: bool) -> ScriptSpec {
    let ext2 = if ensure {
        ServerFeatureExt2Set::all()
    } else {
        ServerFeatureExt2Set::with(&[ServerFeatureExt2::ArchivedLaunchAdmission])
    };
    ScriptSpec::new()
        .organization(fixture)
        .server_features_ext(ServerFeatureExtSet::with(&[ServerFeatureExt::Organization]))
        .server_features_ext2(ext2)
}
