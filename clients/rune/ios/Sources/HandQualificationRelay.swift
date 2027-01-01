#if targetEnvironment(simulator)
import Foundation

/// The check's slow relay for a connection. Blood gets one end of a socketpair; the other end is pumped to the network
/// at once, and bytes from the network come back in small pieces with a pause between them, until the check calls
/// `speedUp()`. A greeting and the session's first picture are then many turns apart, so a turn falls between them. Only
/// the check uses it. The relay's own ends are closed once both pumps have stopped; Blood closes its own end. The latest
/// connection can also be held silent: nothing passes and nothing closes until it is released.
@MainActor
enum QualificationRelay {
    private static var latest: Ends?
    /// A connection that comes after `speedUp()` is fast from the start.
    private static var isFast = false

    /// The end Blood gets, or the network's way unchanged if the pair cannot be made.
    static func relayed(_ network: Int32) -> Int32 {
        var pair: [Int32] = [0, 0]
        guard socketpair(AF_UNIX, SOCK_STREAM, 0, &pair) == 0 else { return network }
        let blood = pair[0], mine = pair[1]
        for fd in [blood, mine, network] { setNoSigPipe(fd) }
        // The way is non-blocking as Blood hands it over; the pump reads it in turn.
        let flags = fcntl(network, F_GETFL)
        if flags >= 0 { _ = fcntl(network, F_SETFL, flags & ~O_NONBLOCK) }
        let ends = Ends(mine, network)
        if isFast { ends.speedUp() }
        latest = ends
        if dials > 0 {
            ends.setSilent(true)
            DispatchQueue.global().asyncAfter(deadline: .now() + dials) { ends.setSilent(false) }
        }
        Thread { pump(from: mine, to: network, ends: ends, shaped: false) }.start()
        Thread { pump(from: network, to: mine, ends: ends, shaped: true) }.start()
        return blood
    }

    /// How much the latest connection has passed on, to the app and from it.
    static var passed: String { latest?.passed() ?? "none" }

    /// How long the next connections pass nothing at first, in seconds, as if each were dialled for that long.
    static var dials = 0.0

    /// Connections from now on are slow until `speedUp()`.
    static func slowDown() { isFast = false }

    /// Stops the slowing, also for later connections: called once the check has typed what it needed to.
    static func speedUp() {
        isFast = true
        latest?.speedUp()
    }

    /// Holds the latest connection still: nothing passes either way and nothing closes, until `unsilenceLatest()`. What a
    /// pump has read waits in it, and passes once the silence is over.
    /// Says whether there was a connection to hold: none when no relayed connection came before.
    @discardableResult
    static func silenceLatest() -> Bool {
        guard let latest else { return false }
        latest.setSilent(true)
        return true
    }

    static func unsilenceLatest() {
        latest?.setSilent(false)
    }

    nonisolated private static func setNoSigPipe(_ fd: Int32) {
        var on: Int32 = 1
        _ = setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &on, socklen_t(MemoryLayout<Int32>.size))
    }

    /// Reads `from` and writes `to`. When `shaped` and the relay is not yet fast, writes go in pieces of 256 bytes with a
    /// 20 ms pause between them. The pump stops when a read or write fails, and then tells the relay.
    nonisolated private static func pump(from: Int32, to: Int32, ends: Ends, shaped: Bool) {
        var buffer = [UInt8](repeating: 0, count: 4096)
        while true {
            let count = readOnce(from, &buffer)
            guard count > 0 else { return ends.stop() }
            ends.waitWhileSilent()
            var sent = 0
            while sent < count {
                let slow = shaped && !ends.isFast()
                let piece = slow ? min(256, count - sent) : count - sent
                guard writeAll(to, buffer, from: sent, count: piece) else { return ends.stop() }
                sent += piece
                ends.passes(piece, toApp: shaped)
                if slow { usleep(20_000) }
            }
        }
    }

    /// `read` again after an interruption, as a system call may be interrupted.
    nonisolated private static func readOnce(_ fd: Int32, _ buffer: inout [UInt8]) -> Int {
        while true {
            let count = read(fd, &buffer, buffer.count)
            if count < 0 && errno == EINTR { continue }
            return count
        }
    }

    nonisolated private static func writeAll(_ fd: Int32, _ buffer: [UInt8], from: Int, count: Int) -> Bool {
        var done = 0
        while done < count {
            let wrote = buffer.withUnsafeBytes { raw in
                write(fd, raw.baseAddress!.advanced(by: from + done), count - done)
            }
            if wrote < 0 && errno == EINTR { continue }
            guard wrote > 0 else { return false }
            done += wrote
        }
        return true
    }
}

/// The relay's own two ends. Each pump calls `stop` when it ends. The first stop shuts both ends, which wakes the other
/// pump; the second stop, once that pump has finished too, closes both. So no descriptor is closed under a pump.
private final class Ends: @unchecked Sendable {
    private let lock = NSLock()
    private var stops = 0
    private var fast = false
    private var silent = false
    private var toApp = 0, fromApp = 0
    private let first: Int32, second: Int32

    init(_ first: Int32, _ second: Int32) {
        self.first = first
        self.second = second
    }

    func stop() {
        lock.lock()
        defer { lock.unlock() }
        stops += 1
        shutdown(first, SHUT_RDWR)
        shutdown(second, SHUT_RDWR)
        if stops == 2 {
            close(first)
            close(second)
        }
    }

    func passes(_ count: Int, toApp: Bool) {
        lock.lock()
        defer { lock.unlock() }
        if toApp { self.toApp += count } else { fromApp += count }
    }

    func passed() -> String {
        lock.lock()
        defer { lock.unlock() }
        return "\(toApp) bytes to the app, \(fromApp) from it\(stops > 0 ? ", ended" : "")"
    }

    func speedUp() {
        lock.lock()
        defer { lock.unlock() }
        fast = true
    }

    func isFast() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return fast
    }

    func setSilent(_ on: Bool) {
        lock.lock()
        defer { lock.unlock() }
        silent = on
    }

    /// Waits while the silence holds, unless a pump has already stopped: then the connection is closing anyway.
    func waitWhileSilent() {
        while isHolding() { usleep(10_000) }
    }

    private func isHolding() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return silent && stops == 0
    }
}
#endif
