//! Which bootstrap stream profiles a kernel admits, and what the host
//! boundary refuses before a generation is ready.

use super::*;

#[test]
fn only_a_lag_screens_kernel_admits_state_sync_on_a_native_stream() {
    for lag_screens in [false, true] {
        let g = gen_of(80, 81, 82);
        let kernel =
            kernel_with_profile(ReadyMode::ChunkFirst, NATIVE).with_lag_screens(lag_screens);
        let mut rig = Rig::of(kernel);
        rig.ok(attach_started(83, std::slice::from_ref(&g.id)));
        let begun = rig.up(g.begin_as(BootstrapStreamProfile::SynthesizedVtStateSync, 100));
        assert_eq!(begun.is_ok(), lag_screens, "lag_screens={lag_screens}");
        assert_eq!(rig.k.staging(&g.id).is_some(), lag_screens);
    }
}

#[test]
fn host_boundary_rejects_profile_and_pre_ready_data_with_typed_errors() {
    let g = gen_of(70, 71, 72);
    let mut rig = Rig::new(ReadyMode::ChunkFirst);
    assert_eq!(rig.k.selected_profile(), BootstrapProfile::SynthesizedVtRaw);
    rig.ok(attach_started(73, std::slice::from_ref(&g.id)));

    let wrong_profile = rig.up(g.begin_as(BootstrapStreamProfile::SynthesizedVtStateSync, 100));
    assert!(matches!(
        wrong_profile,
        Err(KernelError::ProfileMismatch {
            selected: BootstrapProfile::SynthesizedVtRaw,
            incoming: BootstrapStreamProfile::SynthesizedVtStateSync,
        })
    ));
    assert!(rig.k.staging(&g.id).is_none());

    rig.begin(&g, 100);
    let staging_before = rig.k.staging(&g.id).unwrap();
    let key_before = staging_before.key().clone();
    let geometry_before = staging_before.geometry();
    let engine_ready_before = staging_before.engine_ready();
    let protocol_ready_before = staging_before.protocol_ready();
    assert!(staging_before.engine().transcript.is_empty());
    assert!(rig.fx.is_empty());
    assert!(matches!(
        rig.up(g.output(101, b"\xfflive-before-ready")),
        Err(KernelError::GenerationMismatch { .. })
    ));
    assert!(rig.fx.is_empty());
    let history_before_ready = rig.up(g.page(
        b"cursor-0",
        Some(b"cursor-1"),
        b"\xfefuture-history-before-ready",
        0,
    ));
    assert!(matches!(
        history_before_ready,
        Err(KernelError::GenerationMismatch { .. })
    ));
    assert!(rig.fx.is_empty());
    let staging_after = rig.k.staging(&g.id).unwrap();
    assert_eq!(staging_after.key(), &key_before);
    assert_eq!(staging_after.geometry(), geometry_before);
    assert_eq!(staging_after.engine_ready(), engine_ready_before);
    assert_eq!(staging_after.protocol_ready(), protocol_ready_before);
    assert!(staging_after.engine().transcript.is_empty());
    assert!(rig.k.published(&g.id).is_none());
}
