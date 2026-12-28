import Foundation

/// A single owner for the Blood client and the transport. Only complete frames
/// cross the boundary. Dial, authentication and socket I/O run off the UI thread.
@MainActor
final class BloodSession {
    private let configuration: [String: Any]
    private var way: UnsafeMutableRawPointer?
    private var client: UInt64 = 0
    private var pump: Task<Void, Never>?
    private var online = false
    private var attempts = 0
    private var ready = false
    private var placed = false
    private var waiting = Data()
    private var offset = 0
    private var stalled: UInt64?
    private var lastActivity: UInt64 = 0
    private var lastPing: UInt64 = 0
    private var lastHeard: UInt64 = 0
    private var now: UInt64 { DispatchTime.now().uptimeNanoseconds }
    var render: ((Data) -> Bool)?
    var status: ((String, Bool) -> Void)?
    var modifiers: ((UInt32) -> Void)?
    var link: ((String) -> Void)?
    var bell: (() -> Void)?
    var olderServer: (() -> Void)?
    var currentSession: ((String) -> Void)?

    struct Row: Decodable {
        let name: String
        let active: Bool
        let blocked: Int
        let finished: Int
    }

    func sessions() -> [Row] {
        guard placed else { return [] }
        let count = Int(phux_phone_sessions(client, nil, 0))
        guard count > 0, count <= 4_194_304 else { return [] }
        var bytes = [UInt8](repeating: 0, count: count)
        guard phux_phone_sessions(client, &bytes, count) == count else { return [] }
        return (try? JSONDecoder().decode([Row].self, from: Data(bytes))) ?? []
    }

    func select(_ name: String) {
        let bytes = Array(name.utf8)
        guard placed, phux_phone_switch(client, bytes, bytes.count) else { return }
        lastActivity = now
    }

    init(_ configuration: [String: Any]) { self.configuration = configuration }
    isolated deinit { close() }

    private func seed() -> [UInt8] { (0..<12).map { _ in UInt8.random(in: 0...255) } }

    func resize(_ cols: Int, _ rows: Int, _ width: Int, _ height: Int) {
        if client == 0 {
            let name = Array(((configuration["session"] as? String) ?? "").utf8)
            client = phux_open(UInt32(cols), UInt32(rows), seed(), 12, name, name.count, 0, now)
            guard client != 0 else { status?("Couldn’t open the terminal", false); return }
            connect()
        }
        phux_resize(client, UInt32(cols), UInt32(rows), UInt32(width), UInt32(height))
        lastActivity = now
    }

    private func connect() {
        do {
            let identity = configuration["chain_pem"] == nil ? nil : try NativeIdentity(configuration: configuration)
            let bytes = try JSONSerialization.data(withJSONObject: configuration)
            let json = String(decoding: bytes, as: UTF8.self)
            way = json.withCString { phux_blood_way_open($0, identity?.handle) }
            guard way != nil else { throw NativeFailure.message(NativeBridge.error()) }
            status?("Connecting…", false)
            schedule()
        } catch { status?(error.localizedDescription, false) }
    }

    private func schedule() {
        pump?.cancel()
        pump = Task { [weak self] in
            while !Task.isCancelled {
                guard let delay = self?.turn() else { return }
                try? await Task.sleep(for: .milliseconds(delay))
            }
        }
    }

    func close() {
        suspend()
        if client != 0 { phux_close(client); client = 0 }
    }

    func suspend() {
        pump?.cancel()
        pump = nil
        if let way { phux_blood_way_close(way); self.way = nil }
        ready = false
        placed = false
        waiting = Data()
        offset = 0
        stalled = nil
        online = false
    }

    func resume() {
        guard client != 0, way == nil else { return }
        attempts = 0
        phux_lost(client, 1)
        phux_again(client, seed(), 12, now)
        connect()
    }

    private func retry(_ message: String) {
        suspend()
        attempts += 1
        phux_lost(client, UInt32(attempts))
        guard attempts <= 5 else { status?(message, false); return }
        status?("Reconnecting…", false)
        let seconds = min(8, 1 << (attempts - 1))
        pump = Task { [weak self] in
            do { try await Task.sleep(for: .seconds(seconds)) } catch { return }
            guard let self, !Task.isCancelled else { return }
            phux_again(client, seed(), 12, now)
            connect()
        }
    }

    func type(_ text: String, raw: Bool = false) {
        guard ready, !text.isEmpty else { return }
        lastActivity = now
        let bytes = Array(text.utf8)
        if raw {
            phux_type(client, bytes, bytes.count, now)
        } else {
            modifiers?(phux_phone_text(client, bytes, bytes.count, now))
        }
    }

    func key(_ action: UInt32) {
        guard ready else { return }
        lastActivity = now
        modifiers?(phux_phone_action(client, action, now))
    }

    private func drain(_ channel: UInt32) -> Data {
        let count = Int(phux_size(client, channel))
        guard count > 0 else { return Data() }
        var bytes = Data(count: count)
        bytes.withUnsafeMutableBytes { buffer in
            phux_take(client, channel, buffer.bindMemory(to: UInt8.self).baseAddress, count)
        }
        return bytes
    }

    private func receive(_ way: UnsafeMutableRawPointer) -> Bool {
        // Bound a flood so a key or gesture gets the next turn.
        let deadline = now + 4_000_000
        repeat {
            var data: UnsafePointer<UInt8>?
            let count = phux_blood_way_poll(way, &data)
            if count == 0 { return true }
            lastHeard = now
            lastActivity = lastHeard
            if count == -2 { online = true; lastPing = lastHeard; continue }
            if count == -3 { return stop(NativeBridge.error()) }
            guard count > 0, let data else { retry(NativeBridge.error()); return false }
            guard phux_hear(client, data, count, lastHeard) else {
                suspend()
                status?("Invalid server frame", false)
                return false
            }
            if phux_phone_old(client) {
                suspend()
                olderServer?()
                return false
            }
        } while now < deadline
        return true
    }

    private func flush(_ way: UnsafeMutableRawPointer) -> Bool {
        let ok = waiting.withUnsafeBytes { buffer in
            while offset < buffer.count {
                guard buffer.count - offset >= 4 else { return false }
                let length = Int(buffer.loadUnaligned(fromByteOffset: offset, as: UInt32.self).bigEndian) + 4
                guard length <= buffer.count - offset,
                      let start = buffer.bindMemory(to: UInt8.self).baseAddress else { return false }
                let sent = phux_blood_way_send(way, start + offset, length)
                if sent < 0 { return false }
                if sent == 0 {
                    if stalled == nil { stalled = now }
                    return now - (stalled ?? now) < 15_000_000_000
                }
                stalled = nil
                offset += length
            }
            return true
        }
        if !ok { retry("Connection interrupted") }
        return ok
    }

    private func turn() -> Int? {
        guard let way, receive(way) else { return nil }
        guard online else { return 16 }
        if offset < waiting.count {
            guard flush(way) else { return nil }
            if offset < waiting.count { return 8 }
        }
        return step(way)
    }

    private func step(_ way: UnsafeMutableRawPointer) -> Int? {
        if now - lastHeard > 45_000_000_000 { retry("Connection timed out"); return nil }
        if now - lastPing > 15_000_000_000 { phux_ask(client); lastPing = now }
        let date = Date()
        let seconds = Int64(date.timeIntervalSince1970) + Int64(TimeZone.current.secondsFromGMT(for: date))
        let flags = phux_step(client, now, seconds)
        guard present(flags) else { return nil }
        waiting = drain(0)
        offset = 0
        guard flush(way) else { return nil }
        return now - lastActivity < 500_000_000 || flags & 4 != 0 ? 8 : 40
    }

    private func stop(_ message: String) -> Bool {
        suspend()
        status?(message, false)
        return false
    }

    private func present(_ flags: UInt32) -> Bool {
        let cells = drain(1)
        if !cells.isEmpty, render?(cells) != true { return stop("Couldn’t draw the terminal") }
        if drain(2).contains(7) { bell?() }
        let url = drain(3)
        if !url.isEmpty { link?(String(decoding: url, as: UTF8.self)) }
        if flags & 1 != 0 {
            let reason = String(decoding: drain(4), as: UTF8.self)
            return stop(reason.isEmpty ? "Session ended" : reason)
        }
        if flags & 2 != 0 { suspend(); resume(); return false }
        updateAccess(flags)
        return true
    }

    private func updateAccess(_ flags: UInt32) {
        let writable = flags & 32 == 0
        if flags & 8 != 0, !placed || ready != writable {
            attempts = 0
            placed = true
            ready = writable
            if let row = sessions().first(where: \.active) { currentSession?(row.name) }
            status?(writable ? "Connected" : "View only", true)
        }
    }
}
