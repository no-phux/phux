//! A read of the organization in pages.

use super::*;

/// Page 1 of `page(5)`, its rest behind a cursor; returns the request that
/// asks for the rest.
fn first_page_of_two(plane: &mut ControlPlane, request: u32) -> u32 {
    let mut first = page(5);
    first.next_cursor = Some(vec![1]);
    answer(plane, request, page_value(first));
    let sent = commands(plane);
    let [
        (
            next,
            Command::GetOrganization {
                cursor: Some(_), ..
            },
        ),
    ] = sent.as_slice()
    else {
        panic!("expected the read of the rest, got {sent:?}");
    };
    *next
}

fn expired_cursor() -> CommandResult {
    CommandResult::Refused(Refusal::InvalidArgument {
        field: "cursor".to_owned(),
        reason: "expired".to_owned(),
    })
}

#[test]
fn a_read_whose_cursor_expired_starts_again_once_but_never_loops() {
    let (mut plane, seed) = negotiated(true);
    let _ = commands(&mut plane);
    let rest = first_page_of_two(&mut plane, seed.expect("seed"));
    answer(&mut plane, rest, expired_cursor());
    let sent = commands(&mut plane);
    let [(again, Command::GetOrganization { cursor: None, .. })] = sent.as_slice() else {
        panic!("expected a new read, got {sent:?}");
    };
    let rest = first_page_of_two(&mut plane, *again);
    assert_ne!(plane.organization().state(), ReplicaState::Live);
    answer(&mut plane, rest, expired_cursor());
    assert!(commands(&mut plane).is_empty(), "no third read");
    assert!(
        plane
            .take_events()
            .iter()
            .any(|event| matches!(event, Event::OrganizationUnavailable { .. }))
    );
}
