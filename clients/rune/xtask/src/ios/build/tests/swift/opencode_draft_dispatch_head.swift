// Inert probe values for the actual OpenCode dispatch method: the test drives
// the shipped dispatch and the actor, not a copy of either.
import Foundation

final class QualificationOpenCodeResume {
    private(set) var observations = 0

    func observe(surface: RuneView) throws {
        observations += 1
        if observations == 1 {
            throw NativeFailure.message("The resume journey refused this frame.")
        }
    }
}

@MainActor
final class QualificationProbe {
    weak var surface: RuneView?
    var progress = QualificationProgress()
    var openCodeJourney: QualificationOpenCode?
    var openCodeResumeJourney: QualificationOpenCodeResume?
    var didPresent = true
    private(set) var writes: [([String: Any], String)] = []

    func write(_ object: [String: Any], name: String) throws {
        writes.append((object, name))
    }
