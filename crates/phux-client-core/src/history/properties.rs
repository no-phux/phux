use super::{
    DocumentAnchorId, HistoryCache, HistoryCacheConfig, HistoryCacheError, HistoryCursor,
    HistoryLoadState, HistoryPageCheck, MAX_HISTORY_PAGE_ROWS, ViewportAnchor,
};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

fn config(max_bytes: usize, max_materialized_rows: usize) -> HistoryCacheConfig {
    HistoryCacheConfig {
        max_bytes,
        max_materialized_rows,
        ..HistoryCacheConfig::default()
    }
}

// The raw cache is the longest suffix of accepted pages that fits in the byte budget.
fn fitting_suffix(pages: &[(usize, u32, usize)], budget: usize) -> (usize, usize) {
    let mut bytes = 0;
    for (index, &(size, _, _)) in pages.iter().enumerate().rev() {
        if bytes + size > budget {
            return (index + 1, bytes);
        }
        bytes += size;
    }
    (0, bytes)
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 64,
        rng_seed: RngSeed::Fixed(0x4849_5354),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn fifo_payload_and_projection_accounting_matches_model(
        max_bytes in 8_usize..96,
        max_rows in 1_usize..32,
        pages in prop::collection::vec((1_usize..=8, 0_u32..48, 0_usize..48), 2..96),
    ) {
        let cursor = HistoryCursor::new(b"fifo");
        let mut cache = HistoryCache::new(config(max_bytes, max_rows), Some(cursor.clone()));
        let mut projected_rows = Vec::new();

        for (index, &(bytes, declared, reported)) in pages.iter().enumerate() {
            prop_assert_eq!(cache.begin_fetch(), Some(cursor.clone()));
            cache.accept_page(
                &cursor,
                (index + 1) as u64,
                Some(cursor.clone()),
                declared,
                reported,
                &[0; 8][..bytes],
            )?;

            let (first_kept, retained_bytes) = fitting_suffix(&pages[..=index], max_bytes);
            let retained_rows: usize = projected_rows[first_kept..].iter().sum();
            let new_rows = reported.min(declared as usize).min(max_rows);
            // After raw eviction the older projections already fit. If the new
            // projection would overflow the row budget, discard it as a whole.
            let new_rows = if retained_rows + new_rows <= max_rows { new_rows } else { 0 };
            projected_rows.push(new_rows);

            let status = cache.status();
            prop_assert_eq!(status.loaded_pages, index + 1 - first_kept, "page {}", index + 1);
            prop_assert!(
                cache.page_order.iter().map(|id| id.page_seq)
                    .eq((first_kept + 1) as u64..=(index + 1) as u64)
            );
            prop_assert_eq!(cache.retained_payload_bytes_for_tests(), retained_bytes, "page {}", index + 1);
            prop_assert_eq!(status.materialized_rows, retained_rows + new_rows, "page {}", index + 1);
        }
    }

    #[test]
    fn replay_and_conflict_outlive_raw_eviction_until_the_consumed_window_rolls(
        payload in prop::collection::vec(any::<u8>(), 2..32),
        declared_rows in 1_u32..16,
    ) {
        let cursor = HistoryCursor::new(b"replay");
        let mut changed_payload = payload.clone();
        changed_payload[0] ^= 1;
        let mut cache = HistoryCache::new(config(payload.len(), 16), Some(cursor.clone()));

        let accept = |cache: &mut HistoryCache, seq| {
            prop_assert_eq!(cache.begin_fetch(), Some(cursor.clone()));
            Ok(cache.accept_page(&cursor, seq, Some(cursor.clone()), declared_rows, 1, &payload)?)
        };
        let first = accept(&mut cache, 1)?;
        let retained = cache.status();
        prop_assert_eq!(
            cache.accept_page(&cursor, 1, Some(cursor.clone()), declared_rows, 16, &payload),
            Ok(first.clone()),
        );
        prop_assert_eq!(cache.status(), retained);
        let second = accept(&mut cache, 2)?;
        for seq in 3..=64 {
            accept(&mut cache, seq)?;
        }
        prop_assert_eq!(cache.status().loaded_pages, 1);
        prop_assert_eq!(cache.begin_fetch_with_limits(1, 1), Some(cursor.clone()));
        let loading = cache.status();
        prop_assert_eq!(
            cache.check_page(&cursor, 1, Some(&cursor), declared_rows, &payload),
            Ok(HistoryPageCheck::Duplicate(first.clone())),
        );
        for (next, rows, bytes) in [
            (Some(&cursor), declared_rows, changed_payload.as_slice()),
            (Some(&cursor), declared_rows + 1, payload.as_slice()),
            (None, declared_rows, payload.as_slice()),
        ] {
            prop_assert_eq!(
                cache.check_page(&cursor, 1, next, rows, bytes),
                Err(HistoryCacheError::DuplicateConflict),
            );
        }
        prop_assert_eq!(
            cache.accept_page(&cursor, 1, Some(cursor.clone()), declared_rows, 16, &payload),
            Ok(first),
        );
        prop_assert_eq!(&cache.status(), &loading);
        prop_assert_eq!(
            cache.check_page(&cursor, 65, Some(&cursor), 1, &payload),
            Err(HistoryCacheError::PageTooLarge { required: payload.len(), budget: 1 }),
        );
        let _ = cache.cancel_fetch(&cursor);
        prop_assert_eq!(cache.status().state, HistoryLoadState::Idle);

        accept(&mut cache, 65)?;
        prop_assert_eq!(cache.status().loaded_bytes, loading.loaded_bytes);
        prop_assert_eq!(cache.begin_fetch(), Some(cursor.clone()));
        for bytes in [&payload, &changed_payload] {
            prop_assert_eq!(
                cache.check_page(&cursor, 1, Some(&cursor), declared_rows, bytes),
                Err(HistoryCacheError::SequenceGap { expected: 66, actual: 1 }),
            );
        }
        prop_assert_eq!(
            cache.check_page(&cursor, 2, Some(&cursor), declared_rows, &payload),
            Ok(HistoryPageCheck::Duplicate(second)),
        );
    }

    #[test]
    fn cursor_sequences_reset_and_responses_obey_in_flight_limits(
        chains in prop::collection::vec(
            (1_u64..5, 1_u32..48, prop_oneof![1_u32..96, Just(MAX_HISTORY_PAGE_ROWS)]),
            2..6,
        ),
    ) {
        let cursor_at = |index: usize| HistoryCursor::new(&index.to_le_bytes());
        let wrong_cursor = HistoryCursor::new(b"other");
        let mut cache = HistoryCache::new(config(128, 32), Some(cursor_at(0)));

        for (index, &(pages, request_bytes, request_rows)) in chains.iter().enumerate() {
            let cursor = cursor_at(index);
            let oversized = vec![0; request_bytes as usize + 1];
            let exact = &oversized[..request_bytes as usize];
            for seq in 1..=pages {
                let next = if seq < pages {
                    Some(cursor.clone())
                } else {
                    (index + 1 < chains.len()).then(|| cursor_at(index + 1))
                };
                prop_assert_eq!(cache.status().next_page_seq, Some(seq));
                prop_assert_eq!(
                    cache.begin_fetch_with_limits(request_bytes, request_rows),
                    Some(cursor.clone()),
                );
                prop_assert_eq!(cache.begin_fetch(), None);
                let loading = cache.status();
                prop_assert_eq!(
                    cache.check_page(&wrong_cursor, seq, next.as_ref(), request_rows, exact),
                    Err(HistoryCacheError::Gap),
                );
                for wrong_seq in [0, seq + 1] {
                    prop_assert_eq!(
                        cache.check_page(&cursor, wrong_seq, next.as_ref(), request_rows, exact),
                        Err(HistoryCacheError::SequenceGap { expected: seq, actual: wrong_seq }),
                    );
                }
                prop_assert_eq!(
                    cache.check_page(&cursor, seq, next.as_ref(), request_rows, &oversized),
                    Err(HistoryCacheError::PageTooLarge {
                        required: request_bytes as usize + 1,
                        budget: request_bytes as usize,
                    }),
                );
                prop_assert_eq!(
                    cache.check_page(&cursor, seq, next.as_ref(), request_rows + 1, exact),
                    Err(HistoryCacheError::ProjectionTooLarge {
                        required: request_rows as usize + 1,
                        budget: request_rows as usize,
                    }),
                );
                prop_assert_eq!(cache.status(), loading);

                cache.accept_page(&cursor, seq, next.clone(), request_rows, 0, exact)?;
                prop_assert_eq!(cache.status().next_cursor, next);
            }
        }
        prop_assert_eq!(cache.status().state, HistoryLoadState::Complete);
        prop_assert_eq!(cache.status().next_page_seq, None);
        prop_assert_eq!(cache.begin_fetch(), None);
    }

    #[test]
    fn anchor_registrations_preserve_viewport_and_budget_across_raw_eviction(
        max_bytes in 2_usize..64,
        max_rows in 1_u32..8,
        live_rows in any::<u64>(),
    ) {
        let cursor = HistoryCursor::new(b"anchor");
        let row_budget = max_rows as usize;
        let mut cache = HistoryCache::new(config(max_bytes, row_budget), Some(cursor.clone()));
        let pinned = DocumentAnchorId::from_raw(1);
        prop_assert_eq!(cache.begin_fetch(), Some(cursor.clone()));
        cache.accept_page(
            &cursor, 1, Some(cursor.clone()), max_rows, row_budget, &vec![0; max_bytes],
        )?;
        for id in 1..=u64::from(max_rows) {
            cache.register_anchor(DocumentAnchorId::from_raw(id))?;
        }
        cache.pin_viewport(pinned)?;
        cache.note_live_output(live_rows);

        prop_assert_eq!(cache.begin_fetch(), Some(cursor.clone()));
        cache.accept_page(
            &cursor, 2, None, max_rows, row_budget, &vec![1; max_bytes - 1],
        )?;
        prop_assert_eq!(cache.status().loaded_pages, 1);
        prop_assert_eq!(cache.retained_payload_bytes_for_tests(), max_bytes - 1);
        prop_assert_eq!(cache.status().materialized_rows, row_budget);
        prop_assert_eq!(cache.viewport_anchor(), ViewportAnchor::Pinned(pinned));
        prop_assert_eq!(cache.status().unread_rows, live_rows);
        prop_assert_eq!(cache.remaining_anchor_capacity(), 0);
        cache.register_anchor(pinned)?;
        prop_assert_eq!(cache.remaining_anchor_capacity(), 0);

        let extra = DocumentAnchorId::from_raw(u64::from(max_rows) + 1);
        prop_assert_eq!(
            cache.register_anchor(extra),
            Err(HistoryCacheError::ProjectionTooLarge { required: row_budget + 1, budget: row_budget }),
        );
        for id in 1..=u64::from(max_rows) {
            cache.pin_viewport(DocumentAnchorId::from_raw(id))?;
        }
        cache.pin_viewport(pinned)?;
        cache.remove_anchor(pinned);
        prop_assert_eq!(cache.viewport_anchor(), ViewportAnchor::Tail);
        prop_assert_eq!(cache.status().unread_rows, 0);
        prop_assert_eq!(cache.remaining_anchor_capacity(), 1);
        cache.register_anchor(extra)?;
        prop_assert_eq!(cache.remaining_anchor_capacity(), 0);
    }
}
