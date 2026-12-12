// The shipped exact pending-draft guard, compiled with inert input values.
import Foundation

struct InputContext {
    let kind: String
    let label: String?
    let text: String
}

final class RuneInput {
    var context: InputContext?
}

@MainActor
final class QualificationOpenCode {
