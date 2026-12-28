import Dispatch
import Foundation

/// Says when Blood's next turn is: when a server has sent something, or when
/// something is due. Between them the phone sleeps.
@MainActor
final class HandClock {
    private unowned let surface: HandSurface
    private var timer: DispatchWorkItem?
    private var isSoon = false
    private var watched: [Int32: Watch] = [:]

    init(_ surface: HandSurface) { self.surface = surface }

    /// One source for a socket. It reads a copy of the descriptor, for Blood
    /// may close its own while the source still has it.
    private struct Watch {
        /// Which socket the number stood for. A new one can get the same number.
        let file: UInt64
        let source: any DispatchSourceRead
    }

    /// Once, after what is going on now.
    func soon() {
        guard !isSoon else { return }
        isSoon = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            isSoon = false
            surface.turn()
        }
    }

    func follow(_ handle: UInt64) {
        watch(descriptors(handle))
        timer?.cancel(); timer = nil
        let rests = phux_native_rests(handle)
        guard rests != .max else { return }
        if rests == 0 { return soon() }
        let work = DispatchWorkItem { [weak self] in self?.surface.turn() }
        timer = work
        DispatchQueue.main.asyncAfter(deadline: .now() + .nanoseconds(Int(min(rests, UInt64(Int32.max) * 1000))), execute: work)
    }

    func stop() {
        timer?.cancel(); timer = nil
        watch([])
    }

    private func descriptors(_ handle: UInt64) -> [Int32] {
        var all = [Int32](repeating: -1, count: 16)
        while true {
            let count = Int(phux_native_watched(handle, &all, all.count))
            if count <= all.count { return Array(all.prefix(count)) }
            all = [Int32](repeating: -1, count: count)
        }
    }

    private func watch(_ open: [Int32]) {
        var next: [Int32: Watch] = [:]
        for descriptor in open {
            var facts = stat()
            guard fstat(descriptor, &facts) == 0 else { continue }
            let file = UInt64(facts.st_ino)
            if let had = watched[descriptor], had.file == file { next[descriptor] = had }
            else { next[descriptor] = source(descriptor).map { Watch(file: file, source: $0) } }
        }
        for (descriptor, had) in watched where next[descriptor]?.source !== had.source { had.source.cancel() }
        watched = next
    }

    private func source(_ descriptor: Int32) -> (any DispatchSourceRead)? {
        let copy = dup(descriptor)
        guard copy >= 0 else { return nil }
        let source = DispatchSource.makeReadSource(fileDescriptor: copy, queue: .main)
        source.setEventHandler { [weak self] in MainActor.assumeIsolated { self?.surface.turn() } }
        source.setCancelHandler { Darwin.close(copy) }
        source.resume()
        return source
    }
}
