use super::*;
use crate::history::HistoryCacheError;
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: RngSeed::Fixed(0x4255_5359),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn only_busy_responses_for_the_current_cursor_spend_its_retry_budget(
        stale_before_retry in 0..64,
        stale_count in 1..80,
    ) {
        let g = gen_of(37, 137, 237);
        let mut rig = Rig::new(ReadyMode::ChunkFirst);
        rig.publish_with_history(&g, 50, b"old-cursor");
        rig.ok(g.page(b"old-cursor", Some(b"busy-cursor"), b"history", 0));

        for retry in 0..=64 {
            rig.fx.clear();
            if retry == stale_before_retry {
                for _ in 0..stale_count {
                    let stale = rig.up(g.rejected(b"old-cursor", HistoryRejectionReason::Busy, 1, 1));
                    prop_assert!(matches!(stale, Err(KernelError::HistoryCache(HistoryCacheError::Gap))));
                    prop_assert!(rig.fx.is_empty());
                }
            }
            rig.ok(g.rejected(b"busy-cursor", HistoryRejectionReason::Busy, 1, 1));
            prop_assert_eq!(requests_history(&rig.fx, b"busy-cursor"), retry < 64);
        }
        prop_assert_eq!(rig.history_state(&g.id), HistoryLoadState::Tombstoned);
    }
}
