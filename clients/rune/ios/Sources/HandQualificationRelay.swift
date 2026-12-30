#if targetEnvironment(simulator)
import Foundation

/// The check's slow relay for one connection. Blood gets one end of a socketpair; the other end is pumped to the network
/// at once, and bytes from the network come back in small pieces with a pause between them. A greeting and the
/// session's first picture are then many turns apart, so a turn falls between them. Only the check uses it. Closing either
/// end closes the relay's own ends, and nothing else: Blood closes its own end.
enum QualificationRelay {
    /// The end Blood gets, or the network's way unchanged if the pair cannot be made.
    static func relayed(_ network: Int32) -> Int32 {
        var pair: [Int32] = [0, 0]
        guard socketpair(AF_UNIX, SOCK_STREAM, 0, &pair) == 0 else { return network }
        let blood = pair[0], mine = pair[1]
        for fd in [blood, mine, network] { setNoSigPipe(fd) }
        let ends = Ends(mine, network)
        Thread { pump(from: mine, to: network, ends: ends, pieceBytes: Int.max, pause: 0) }.start()
        Thread { pump(from: network, to: mine, ends: ends, pieceBytes: 256, pause: 0.02) }.start()
        return blood
    }

    private static func setNoSigPipe(_ fd: Int32) {
        var on: Int32 = 1
        _ = setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &on, socklen_t(MemoryLayout<Int32>.size))
    }

    /// Reads `from` and writes `to` in pieces of `pieceBytes`, pausing `pause` seconds after each piece. Ends both of the
    /// relay's ends when either side stops.
    private static func pump(from: Int32, to: Int32, ends: Ends, pieceBytes: Int, pause: TimeInterval) {
        var buffer = [UInt8](repeating: 0, count: 4096)
        while true {
            let count = read(from, &buffer, buffer.count)
            guard count > 0 else { return ends.end() }
            var sent = 0
            while sent < count {
                let piece = min(pieceBytes, count - sent)
                guard writeAll(to, buffer, from: sent, count: piece) else { return ends.end() }
                sent += piece
                if pause > 0 { usleep(UInt32(pause * 1_000_000)) }
            }
        }
    }

    private static func writeAll(_ fd: Int32, _ buffer: [UInt8], from: Int, count: Int) -> Bool {
        var done = 0
        while done < count {
            let wrote = buffer.withUnsafeBytes { raw in
                write(fd, raw.baseAddress!.advanced(by: from + done), count - done)
            }
            guard wrote > 0 else { return false }
            done += wrote
        }
        return true
    }
}

/// The relay's own two ends, closed once. Shutting both first wakes a pump blocked in `read`.
private final class Ends: @unchecked Sendable {
    private let lock = NSLock()
    private var open = true
    private let first: Int32, second: Int32

    init(_ first: Int32, _ second: Int32) {
        self.first = first
        self.second = second
    }

    func end() {
        lock.lock()
        defer { lock.unlock() }
        guard open else { return }
        open = false
        shutdown(first, SHUT_RDWR)
        shutdown(second, SHUT_RDWR)
        close(first)
        close(second)
    }
}
#endif
