"""Execute the shipped Swift frame/evidence policies, not Python copies."""
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from test_ios_build import build


@unittest.skipUnless(sys.platform == "darwin", "Swift host execution needs Xcode")
class NativeFramePolicyTests(unittest.TestCase):
    def test_composer_delivery_diagnostics_are_strict_and_change_sensitive(self):
        ios = Path(__file__).resolve().parents[1] / "ios"
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            main = root / "main.swift"
            main.write_bytes((ios / "Tests/ComposerDelivery.swift").read_bytes())
            compiled = subprocess.run([
                "/usr/bin/xcrun", "--sdk", "macosx", "swiftc", "-swift-version", "6",
                "-warnings-as-errors", str(ios / "Sources/QualificationEvidence.swift"),
                str(main), "-o", str(root / "delivery"),
            ], env=build.apple_environment(root), capture_output=True, text=True, timeout=120)
            self.assertEqual(compiled.returncode, 0, compiled.stderr)
            subprocess.run([str(root / "delivery")], check=True, timeout=10)

    def test_failed_drawables_and_unpresented_evidence_never_claim_success(self):
        source = Path(__file__).resolve().parents[1] / "ios/Sources/FrameCadence.swift"
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            evidence = source.with_name("QualificationEvidence.swift")
            main = root / "main.swift"
            main.write_text("""
import Foundation
var cadence = FrameCadence()
precondition(cadence.acceptsWake(timerScheduled: true))
for expected in [0.05, 0.1, 0.2, 0.25, 0.25, 0.25, 0.25, 0.25] {
    precondition(cadence.nextWake(drew: false, after: nil) == expected)
    // Ordinary input/network wakes cannot turn a pending retry into 120 Hz
    // acquisition attempts, but a cancelled retry may be rearmed.
    precondition(!cadence.acceptsWake(timerScheduled: true))
    precondition(cadence.acceptsWake(timerScheduled: false))
}
precondition(cadence.nextWake(drew: false, after: 0.01) == 0.01)
precondition(cadence.nextWake(drew: false, after: 10) == 0.25)
precondition(cadence.nextWake(drew: true, after: nil) == nil)
precondition(cadence.nextWake(drew: false, after: nil) == 0.05)
cadence.reset()
precondition(cadence.acceptsWake(timerScheduled: true))
precondition(cadence.nextWake(drew: false, after: .infinity) == 0.05)
precondition(cadence.nextWake(drew: true, after: .nan) == nil)
precondition(cadence.nextWake(drew: true, after: -1) == 0.001)
precondition(cadence.nextWake(drew: true, after: 2) == 2)

let marker = "RUNE_IOS_INPUT_OK"
let witness = "[[" + marker + "]]"
let session = "qualification"
let report: [String: Any] = [
    "connected": true, "session": session, "marker_seen": true, "frames": UInt64(7), "terminal_id": "@1",
    "input_ready": true, "input_refusals": UInt64(0)
]
func tree(_ text: String, grid: String = "grid-@1") -> [String: Any] {
    ["role": "window", "children": [
        ["role": "group", "key": grid, "children": [["role": "label", "name": text]]]
    ]]
}
@MainActor func publish(_ tree: [String: Any], drew: Bool = true,
             source: [String: Any] = report) throws -> [(String, [String: Any])] {
    var writes: [(String, [String: Any])] = []
    _ = try QualificationEvidence.publish(report: source, tree: tree, session: session, marker: marker,
        didPresent: drew, write: { value, name in writes.append((name, value)) })
    return writes
}
// The live grid can be ahead of the frame that Rune actually presented.
let stale = try publish(tree("sh-3.2$"))
precondition(stale.isEmpty, "stale tree must not publish readiness")
let undrawn = try publish(tree(witness), drew: false)
precondition(undrawn.isEmpty, "undrawn frame is not proof")
let wrongTerminal = try publish(tree(witness, grid: "grid-@2"))
precondition(wrongTerminal.isEmpty, "wrong terminal is not proof")
let wrongPhase = try publish(tree("[[" + marker + "_RESUMED]]"))
precondition(wrongPhase.isEmpty, "phase prefix is not proof")
let splitPhase: [String: Any] = ["role": "group", "key": "grid-@1", "children": [
    ["role": "label", "name": "[[" + marker], ["role": "label", "name": "_RESUMED]]"]
]]
let splitWrongPhase = try publish(splitPhase)
precondition(splitWrongPhase.isEmpty, "a wrapped phase suffix cannot make the initial phase ready")
let bareMarker = try publish(tree(marker))
precondition(bareMarker.isEmpty, "only the command's closed witness is proof")
let metadataOnly = try publish(["name": witness, "children": []])
precondition(metadataOnly.isEmpty, "metadata is not terminal text")
let saved = try publish(tree(witness))
precondition(saved.map { $0.0 } == ["rune-tree.json", "rune-qualification.json"],
    "readiness must be published last")
let treeEvidence = saved[0].1["qualification"] as! [String: Any]
precondition(treeEvidence["marker"] as? String == marker)
precondition(treeEvidence["frames"] as? UInt64 == 7)
precondition(treeEvidence["terminal_id"] as? String == "@1")
precondition(saved[1].1["tree_marker_seen"] as? Bool == true)
precondition(saved[1].1["tree_frames"] as? UInt64 == 7)
let wrapped: [String: Any] = ["role": "group", "key": "grid-@1", "children": [
    ["role": "label", "name": "[[RUNE_IOS_"], ["role": "label", "name": "INPUT_OK]]"]
]]
let wrappedSaved = try publish(wrapped)
precondition(wrappedSaved.count == 2, "soft-wrapped marker remains valid")
let challenge = "FRESH"
precondition(!QualificationEvidence.presents(challenge, terminal: "@1", tree: tree(witness)))
precondition(!QualificationEvidence.presents(challenge, terminal: "@1", tree: tree("FRESH")))
precondition(!QualificationEvidence.presents(challenge, terminal: "@1", tree: tree("[[FRESH]]", grid: "grid-@2")))
precondition(QualificationEvidence.presents(challenge, terminal: "@1", tree: tree("[[FRESH]]")))

// A live composer receipt can precede its output in the presented tree.
// Only that same selected grid may close the initial composer claim.
let composerMarker = "RUNE_IOS_COMPOSER_OK"
let composerWitness = "[[" + composerMarker + "]]"
let composerReport = report.merging([
    "composer_through_native": true, "composer": ["draft_empty": true, "pending": false]
]) { _, new in new }
for text in [witness, witness + composerMarker, witness + "[RUNE_IOS_COMPOSER_OK]",
             witness + "[[RUNE_IOS_COMPOSER_OK", witness + "[[RUNE_IOS_COMPOSER_OK_OLD]]",
             witness + #"printf '\\133\\133RUNE_IOS_COMPOSER_OK\\135\\135'"#] {
    let early = try publish(tree(text), source: composerReport)
    precondition(early.isEmpty, "a receipt or encoded command cannot replace presented composer output")
}
var otherComposer = tree(witness)
otherComposer["children"] = (otherComposer["children"] as! [[String: Any]]) + [
    ["role": "group", "key": "grid-other", "children": [["role": "label", "name": composerWitness]]]
]
let otherComposerWrites = try publish(otherComposer, source: composerReport)
precondition(otherComposerWrites.isEmpty,
    "another grid cannot supply composer output")
for role in ["group", "button", "text-input"] {
    let spoofed: [String: Any] = ["role": "group", "key": "grid-@1", "name": composerWitness,
        "qualification": ["composer": composerWitness], "children": [
            ["role": "label", "name": witness], ["role": role, "name": composerWitness]
        ]]
    let spoofedWrites = try publish(spoofed, source: composerReport)
    precondition(spoofedWrites.isEmpty, "metadata and non-label names cannot supply composer output")
}
var composerProgress = QualificationProgress()
precondition(composerProgress.claimInput(when: true))
var composerWrites: [(String, [String: Any])] = []
try composerProgress.publish {
    try QualificationEvidence.publish(report: composerReport, tree: tree(witness),
        session: session, marker: marker, didPresent: true,
        write: { value, name in composerWrites.append((name, value)) })
}
precondition(!composerProgress.finished && composerWrites.isEmpty,
    "a stale presented tree must wait without publishing readiness")
let nextComposerReport = composerReport.merging(["frames": UInt64(8)]) { _, new in new }
let composerTree: [String: Any] = ["role": "group", "key": "grid-@1", "children": [
    ["role": "label", "name": witness],
    ["role": "label", "name": "[[RUNE_IOS_\\n"],
    ["role": "label", "name": "COMPOSER_OK]]"]
]]
try composerProgress.publish {
    try QualificationEvidence.publish(report: nextComposerReport, tree: composerTree,
        session: session, marker: marker, didPresent: true,
        write: { value, name in composerWrites.append((name, value)) })
}
precondition(composerProgress.finished && composerWrites.map { $0.0 } == ["rune-tree.json", "rune-qualification.json"])
precondition(composerWrites[1].1["tree_frames"] as? UInt64 == 8,
    "readiness must describe the later frame containing both output witnesses")
composerProgress.publish {
    preconditionFailure("the finished composer proof must not write again")
}
let resumedMarker = marker + "_RESUMED"
let resumedReport = report.merging(["resumed_identity": true]) { _, new in new }
var resumedWrites: [String] = []
let resumedReady = try QualificationEvidence.publish(report: resumedReport,
    tree: tree("[[" + resumedMarker + "]]"), session: session, marker: resumedMarker,
    didPresent: true, write: { _, name in resumedWrites.append(name) })
precondition(resumedReady && resumedWrites == ["rune-tree.json", "rune-qualification.json"],
    "an identity-only resume does not claim another composer send")
let resumedClaim = resumedReport.merging(["composer_through_native": true]) { _, new in new }
let claimedResumeReady = try QualificationEvidence.publish(report: resumedClaim,
    tree: tree("[[" + resumedMarker + "]]"), session: session, marker: resumedMarker,
    didPresent: true, write: { _, _ in preconditionFailure("a composer claim still requires its own witness") })
precondition(!claimedResumeReady)

// A previous ready injection is not a current-ready success snapshot.
for (phaseMarker, hasComposer) in [(marker, true), (resumedMarker, false)] {
    var observed = (hasComposer ? composerReport : report).merging([
        "input_ready": false, "frames": UInt64(20)
    ]) { _, new in new }
    let phaseTree = tree("[[" + phaseMarker + "]]" + (hasComposer ? composerWitness : ""))
    var publishing = QualificationProgress()
    precondition(publishing.claimInput(when: true))
    var publicationWrites: [(String, [String: Any])] = []
    try publishing.publish {
        try QualificationEvidence.publish(report: observed, tree: phaseTree, session: session,
            marker: phaseMarker, didPresent: true,
            write: { value, name in publicationWrites.append((name, value)) })
    }
    precondition(!publishing.finished && publicationWrites.isEmpty,
        "a not-ready snapshot must wait without writing success")
    observed["input_ready"] = true
    observed["frames"] = UInt64(21)
    try publishing.publish {
        try QualificationEvidence.publish(report: observed, tree: phaseTree, session: session,
            marker: phaseMarker, didPresent: true,
            write: { value, name in publicationWrites.append((name, value)) })
    }
    precondition(publishing.finished &&
        publicationWrites.map { $0.0 } == ["rune-tree.json", "rune-qualification.json"])
    precondition(publicationWrites[1].1["tree_frames"] as? UInt64 == 21)
    precondition(!publishing.claimInput(when: true))
    publishing.publish { preconditionFailure("a published witness must stay one-shot") }
}
for count in [NSNull(), UInt64(1), "0"] as [Any] {
    let dirty = report.merging(["input_refusals": count]) { _, new in new }
    let dirtyWrites = try publish(tree(witness), source: dirty)
    precondition(dirtyWrites.isEmpty, "a clean success requires a present zero refusal count")
}
var missingCount = report
missingCount.removeValue(forKey: "input_refusals")
let missingCountWrites = try publish(tree(witness), source: missingCount)
precondition(missingCountWrites.isEmpty)
for snapshot in [NSNull(), ["draft_empty": false, "pending": false],
                 ["draft_empty": true, "pending": true], [:]] as [Any] {
    let incomplete = composerReport.merging(["composer": snapshot]) { _, new in new }
    var publishing = QualificationProgress()
    var names: [String] = []
    try publishing.publish {
        try QualificationEvidence.publish(report: incomplete, tree: tree(witness + composerWitness),
            session: session, marker: marker, didPresent: true, write: { _, name in names.append(name) })
    }
    precondition(!publishing.finished && names.isEmpty,
        "output cannot replace a completed composer receipt state")
    try publishing.publish {
        try QualificationEvidence.publish(report: composerReport, tree: tree(witness + composerWitness),
            session: session, marker: marker, didPresent: true, write: { _, name in names.append(name) })
    }
    precondition(publishing.finished && names == ["rune-tree.json", "rune-qualification.json"])
    publishing.publish { preconditionFailure("a cleared composer receipt must publish only once") }
}
enum WriteFailure: Error { case tree }
var names: [String] = []
do {
    _ = try QualificationEvidence.publish(report: report, tree: tree(witness), session: session, marker: marker,
        didPresent: true, write: { _, name in
            names.append(name)
            throw WriteFailure.tree
        })
    preconditionFailure("write failure must propagate")
} catch WriteFailure.tree {}
precondition(names == ["rune-tree.json"], "failed tree write cannot publish readiness")

// Execute the actual policy used before QualificationProbe injects UIKit input.
// First connection expiry is terminal even if another connection later attaches.
var expired = QualificationProgress()
precondition(!expired.claimInput(when: false))
precondition(expired.claimFailure())
precondition(!expired.claimInput(when: true), "late recovery cannot inject the resumed witness")
expired.publish { preconditionFailure("late ready cannot overwrite the failed report") }
precondition(!expired.claimFailure(), "a later error cannot overwrite the first failure")
precondition(expired.finished && !expired.injected, "failure is latched")
// Opening/editing a composer can change readiness after initial input.
// Never queue Send on an observed closed gate, and never retry once queued.
var composerStep = QualificationComposerStep.edit
var composerPresses = 0
composerStep = composerStep.afterSend(inputReady: false) {
    composerPresses += 1
    return true
}
precondition(composerStep == .edit && composerPresses == 0,
    "not-ready composer must wait without dispatch")
composerStep = composerStep.afterSend(inputReady: true) {
    composerPresses += 1
    return false // unavailable control: nothing queued
}
precondition(composerStep == .edit && composerPresses == 1)
composerStep = composerStep.afterSend(inputReady: true) {
    composerPresses += 1
    return true
}
precondition(composerStep == .receipt && composerPresses == 2)
for ready in [false, true] {
    composerStep = composerStep.afterSend(inputReady: ready) {
        preconditionFailure("an accepted Send must never be queued again")
    }
    precondition(composerStep == .receipt && composerPresses == 2)
}
let unopenedComposer = QualificationComposerStep.open.afterSend(inputReady: true) {
    preconditionFailure("an unopened composer cannot queue Send")
}
precondition(unopenedComposer == .open)
// PHUX-834: a drawn frame before the attach is acknowledged types nothing,
// however long it waits; input_ready alone arms the one-shot.
var attaching = QualificationProgress()
for _ in 0..<3 {
    precondition(!attaching.claimInput(shown: true, inputReady: false, refusals: 0),
        "a frame without input_ready is not ready")
}
precondition(!attaching.injected && !attaching.refusedAfterReady(refusals: 0))
precondition(!attaching.claimInput(shown: false, inputReady: true, refusals: 0))
precondition(attaching.claimInput(shown: true, inputReady: true, refusals: 2))
precondition(!attaching.claimInput(shown: true, inputReady: true, refusals: 2), "still one-shot")
precondition(!attaching.refusedAfterReady(refusals: 2), "earlier refusals are not this input's")
precondition(attaching.refusedAfterReady(refusals: 3), "a refusal after input_ready fails")
var connected = QualificationProgress()
precondition(connected.claimInput(when: true))
precondition(!connected.claimInput(when: true), "a live connection injects only once")
connected.publish { false }
precondition(!connected.finished, "waiting for the rendered tree is not failure")
connected.publish { true }
precondition(connected.finished)
precondition(connected.claimFailure(), "a post-success lifecycle failure must still be reported")
connected.publish { preconditionFailure("lifecycle failure cannot become success") }

// A reconnect can leave the witness visible after the live session disappears.
var reconnecting = QualificationProgress()
precondition(reconnecting.claimInput(when: true))
var reconnectWrites: [String] = []
for (observation, live) in [
    (report.merging(["session": NSNull()]) { _, new in new }, false),
    (report.merging(["session": "another-session"]) { _, new in new }, false),
    (report.merging(["connected": false]) { _, new in new }, false),
    (report, true),
    (report, true)
] {
    try reconnecting.publish {
        try QualificationEvidence.publish(report: observation, tree: tree(witness), session: session, marker: marker,
            didPresent: true, write: { _, name in reconnectWrites.append(name) })
    }
    precondition(reconnecting.finished == live, "only a live observation of the requested session can finish")
    precondition(!reconnecting.claimInput(when: live), "reconnect cannot reinject the witness")
    precondition(reconnectWrites == (live ? ["rune-tree.json", "rune-qualification.json"] : []))
}

// The failure report acknowledges seal cleanup, including a failed seal.
// Neither callback fabricates frame counts or a rendered-input success.
var preparation: [String] = []
QualificationEvidence.preparationFailure(
    seal: { preparation.append("seal-returned") },
    publish: {
        precondition(preparation == ["seal-returned"])
        preparation.append("original-failure-published")
    })
precondition(preparation == ["seal-returned", "original-failure-published"])
""")
            compiled = subprocess.run(["/usr/bin/xcrun", "--sdk", "macosx", "swiftc", "-swift-version", "6",
                            "-warnings-as-errors", str(source), str(evidence), str(main), "-o", str(root / "cadence")],
                           env=build.apple_environment(root), capture_output=True, text=True, timeout=120)
            self.assertEqual(compiled.returncode, 0, compiled.stderr)
            subprocess.run([str(root / "cadence")], check=True, timeout=10)


if __name__ == "__main__":
    unittest.main()
