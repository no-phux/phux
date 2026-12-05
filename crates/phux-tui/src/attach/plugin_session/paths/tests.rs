//! Projection unit tests, distinct from the real native attach/search tests.
use super::*;
use phux_protocol::wire::frame::{PathErrorCode, PathKind, PathQueryError, PathResults, PathRow};
fn answer(paths: Vec<String>, status: PathStatus) -> PathAnswer {
    PathAnswer::Native(Ok(PathResults {
        root: "/captured".into(),
        parent: Some("/".into()),
        rows: paths
            .into_iter()
            .map(|path| PathRow {
                path,
                kind: PathKind::File,
            })
            .collect(),
        status,
    }))
}
#[test]
fn portable_path_warming_is_partial_and_failures_are_not_complete_empty_success() {
    let EffectResult::Success {
        value: EffectValue::Paths { paths, truncated },
    } = project(answer(Vec::new(), PathStatus::Warming))
    else {
        panic!("expected bounded partial native data")
    };
    assert!(paths.is_empty() && truncated);
    assert!(matches!(
        project(PathAnswer::Native(Err(PathQueryError {
            root: "/captured".into(),
            code: PathErrorCode::PermissionDenied,
            message: "denied".into()
        }))),
        EffectResult::Refused { .. }
    ));
    assert!(matches!(
        project(PathAnswer::Error(
            ErrorCode::Unsupported,
            "feature unavailable".into()
        )),
        EffectResult::Unsupported { .. }
    ));
    assert!(answer(Vec::new(), PathStatus::Complete).rooted_at("/captured"));
    assert!(!answer(Vec::new(), PathStatus::Complete).rooted_at("/another-caller"));
}
#[test]
fn portable_path_projection_enforces_all_wire_bounds_without_inventing_paths() {
    let ordinary: Vec<_> = (0..200)
        .map(|index| format!("/captured/{index}-{}", "é".repeat(80)))
        .collect();
    let mut paths = vec![
        String::new(),
        "\0".into(),
        "🦀".repeat(MAX_PATH_BYTES),
        ordinary[0].clone(),
        ordinary[0].clone(),
    ];
    paths.extend(ordinary);
    let EffectResult::Success { value } = project(answer(paths.clone(), PathStatus::Complete))
    else {
        panic!("expected bounded paths")
    };
    assert!(value.validate_bounds().is_ok());
    let EffectValue::Paths {
        paths: projected,
        truncated,
    } = value
    else {
        panic!("wrong value")
    };
    assert!(truncated && !projected.is_empty());
    assert!(projected.iter().all(|path| paths.contains(path)));
    let EffectResult::Success {
        value: EffectValue::Paths { paths, truncated },
    } = project(answer(
        (0..200).map(|index| format!("/{index}")).collect(),
        PathStatus::Complete,
    ))
    else {
        panic!("paths")
    };
    assert_eq!(paths.len(), MAX_PATHS);
    assert!(truncated);
}
