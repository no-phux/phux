import Foundation

struct InputContext {}
struct Bridge {
    func input(_ operation: [String: Any], context: InputContext) throws -> [String: Any] {
        operation
    }
}
struct Link { var isPaused = true }

@MainActor final class View {
    let active = true
    let bridge: Bridge? = Bridge()
    var displayLink: Link? = Link()
    var timer: DispatchWorkItem?
    var cadence = FrameCadence()
    var inputWakePending = false
    var frames = 0
    var resumes = 0
    func fail(_ error: Error) { fatalError("\(error)") }
    func resumeDrawing() { resumes += 1 }
    func drawFrame() {
        inputWakePending = false
        cadence.ticked()
        frames += 1
    }
    // VIEW METHODS

    func edit(_ op: String) {
        let result = send(["op": op], context: InputContext())
        precondition(result?["op"] as? String == op)
    }
}

let view = View()
view.edit("preedit")
view.edit("text")
precondition(view.frames == 0 && view.resumes == 0)
DispatchQueue.main.async {
    precondition(view.frames == 1 && view.resumes == 0)
    view.displayLink?.isPaused = false
    view.edit("key")
    DispatchQueue.main.async {
        precondition(view.frames == 1 && view.resumes == 1)
        view.displayLink?.isPaused = true
        view.edit("replace")
        view.drawFrame() // A layout or runtime frame got there first.
        DispatchQueue.main.async {
            precondition(view.frames == 2 && view.resumes == 1)
            exit(0)
        }
    }
}
dispatchMain()
