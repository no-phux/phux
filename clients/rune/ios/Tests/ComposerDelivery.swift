import Foundation

// Execute the shipped allowlist with JSON-shaped Rust values, not a test copy.
func snapshot(_ source: Any?) -> NSDictionary {
    ComposerDeliveryEvidence.snapshot(source) as! NSDictionary
}
let invalid: NSDictionary = ["invalid": true]
precondition(ComposerDeliveryEvidence.snapshot(nil) is NSNull)
precondition(ComposerDeliveryEvidence.snapshot(NSNull()) is NSNull)
let empty: [String: Any] = ["pending_id": NSNull(), "last_result": NSNull()]
precondition(snapshot(empty).isEqual(to: empty))
for pending in [UInt64(1), UInt64.max] {
    let object: [String: Any] = ["pending_id": pending, "last_result": NSNull()]
    precondition(snapshot(object).isEqual(to: object))
}
for value: Any in [true, false, 0, -1, 1.5, "7", [], ["secret": "PRIVATE"]] {
    precondition(snapshot(["pending_id": value, "last_result": NSNull()]).isEqual(invalid))
}
precondition(snapshot(["pending_id": NSNull()]).isEqual(invalid))
precondition(snapshot(empty.merging(["secret": "PRIVATE"]) { _, new in new }).isEqual(invalid))
precondition(snapshot("PRIVATE").isEqual(invalid))

let result: [String: Any] = [
    "delivery_id": UInt64(7), "outcome": "delivered",
    "same_text": true, "composing": false, "cleared": true,
]
func observed(_ result: Any) -> NSDictionary {
    snapshot(["pending_id": NSNull(), "last_result": result])
}
for outcome in ["delivered", "refused", "unknown"] {
    let settled = result.merging(["outcome": outcome, "cleared": outcome == "delivered"]) { _, new in new }
    let object: [String: Any] = ["pending_id": NSNull(), "last_result": settled]
    // Exercise the actual JSON decode boundary too.
    let encoded = try JSONSerialization.data(withJSONObject: object)
    let decoded = try JSONSerialization.jsonObject(with: encoded)
    precondition(snapshot(decoded).isEqual(to: object))
}
for key in result.keys {
    var missing = result
    missing.removeValue(forKey: key)
    precondition(observed(missing).isEqual(invalid))
}
for key in ["same_text", "composing", "cleared"] {
    for value: Any in [0, 1, "true", NSNull()] {
        precondition(observed(result.merging([key: value]) { _, new in new }).isEqual(invalid))
    }
}
for value: Any in [NSNull(), true, 0, -1, "7", 1.5] {
    precondition(observed(result.merging(["delivery_id": value]) { _, new in new }).isEqual(invalid))
}
for value: Any in ["PRIVATE-ERROR", 1, NSNull()] {
    precondition(observed(result.merging(["outcome": value]) { _, new in new }).isEqual(invalid))
}
precondition(observed(result.merging(["cleared": false]) { _, new in new }).isEqual(invalid))
precondition(observed(result.merging(["outcome": "unknown"]) { _, new in new }).isEqual(invalid))
precondition(observed(result.merging(["composing": true]) { _, new in new }).isEqual(invalid))
let rejected = observed(result.merging(["text": "PRIVATE-DRAFT"]) { _, new in new })
precondition(rejected.isEqual(invalid))
let rejectedBytes = try JSONSerialization.data(withJSONObject: rejected)
precondition(!String(decoding: rejectedBytes, as: UTF8.self).contains("PRIVATE"))

// A changed settlement is visible to recordProbe's NSDictionary comparison.
let before: NSDictionary = ["composer_delivery": snapshot(empty)]
let settled: NSDictionary = ["composer_delivery": observed(result)]
precondition(!before.isEqual(settled))
precondition(settled.isEqual(["composer_delivery": observed(result)] as NSDictionary))
for changes: [String: Any] in [
    ["delivery_id": UInt64(8)], ["outcome": "unknown", "cleared": false],
    ["same_text": false, "cleared": false], ["composing": true, "cleared": false],
] {
    let changed: NSDictionary = [
        "composer_delivery": observed(result.merging(changes) { _, new in new }),
    ]
    precondition(!settled.isEqual(changed))
}
