//! Unexpected receipt-read replies are unknown, never evidence of commitment.
use super::*;

#[test]
fn another_operations_valid_receipt_cannot_acknowledge_this_intention() {
    use phux_protocol::ids::{ArrangementKey, AuthorityId, OperationId, ResourceKey, Revision};
    let mut receipt = Committed::new(OperationId::new([0xab; 16]).unwrap(), Revision::new(1))
        .with_creation(
            Some(AuthorityId::new([2; 16]).unwrap()),
            Some(ArrangementKey::new([4; 16]).unwrap()),
            Some([5; 16]),
            None,
        );
    receipt.resource = Some(ResourceKey::new([3; 16]).unwrap());
    let session = "aebagbafaydqqcikbmga2dqpca";
    let original = phux_protocol::ids::hex16(receipt.operation.as_bytes());
    assert!(project(session, &original.to_ascii_uppercase(), &receipt).is_ok());
    let requested = phux_protocol::ids::hex16(&[0xac; 16]);
    let error = project(session, &requested, &receipt).unwrap_err();
    assert_eq!(error.document(&requested)["error"]["outcome"], "unknown");
}
