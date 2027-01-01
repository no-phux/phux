import Foundation

/// Errors contain no remote output: pair JSON and stderr may contain credentials.
public enum TailnetPairingError: Error, Sendable, Equatable, LocalizedError {
    case systemTunnelRequired, otherTailnet, invalidPeer, invalidUsername
    case phuxNotInstalled, pairFailed, quicRequired, invalidPairing, destinationMismatch
    /// The jump host, named by its machine name, failed before the computer was tried.
    case jumpHost(String, SSHFailure)
    /// The jump host signed in but could not reach the computer's SSH.
    case unreachableThroughJumpHost(String)

    public var errorDescription: String? {
        switch self {
        case .systemTunnelRequired:
            "Turn on the Tailscale VPN on this phone, then try again."
        case .otherTailnet:
            "The phone's Tailscale VPN must use the same tailnet as the computer picker."
        case .invalidPeer:
            "Choose an online macOS or Linux computer with a tailnet address."
        case .invalidUsername:
            "Enter the computer's account username, without spaces or control characters."
        case .phuxNotInstalled:
            "Install phux on this computer first. This app does not install or change its server."
        case .pairFailed:
            "Pairing failed. Check that a current phux server is already running in paired mode with QUIC enabled."
        case .quicRequired:
            "This server needs a reachable QUIC listener. Enable QUIC on the computer, then try again."
        case .invalidPairing:
            "The computer returned an unsupported pairing document. Update phux on the computer."
        case .destinationMismatch:
            "The pairing destination does not match the computer selected from your tailnet."
        case let .jumpHost(name, .keyOnly):
            "The jump host \(name) accepts only SSH key sign-in, which Phux doesn't do."
        case let .jumpHost(name, .authenticationFailed):
            "The jump host \(name) refused that sign-in. Check its account name, and its password if it doesn't use Tailscale SSH."
        case let .jumpHost(name, .hostKeyMismatch(keys)):
            keys.explanation(of: "the jump host \(name)")
        case let .jumpHost(name, _):
            "Phux couldn't reach the jump host \(name). Check that it's online, on this tailnet, and has SSH on."
        case let .unreachableThroughJumpHost(name):
            "The jump host \(name) couldn't reach this computer's SSH."
        }
    }
}

/// A computer to sign in to first, reaching the chosen one through it (one
/// hop, as `ssh -J`). It is a peer from the same netmap, so it is checked,
/// and its host key held, exactly as a chosen computer's would be.
public struct TailnetJumpHost: Sendable, Equatable {
    public var peer: TailnetPeer
    public var username: String
    public var password: String?

    public init(peer: TailnetPeer, username: String, password: String? = nil) {
        self.peer = peer
        self.username = username
        self.password = password
    }

    /// `account@machine` (or `machine`, signing in as `fallbackUser`) as the
    /// peer it names, by machine or MagicDNS name. Nil when nothing
    /// in `peers` matches or the account is not a valid login.
    public static func parse(
        _ spec: String, fallbackUser: String, among peers: [TailnetPeer]
    ) -> TailnetJumpHost? {
        let spec = spec.trimmingCharacters(in: .whitespaces)
        let at = spec.lastIndex(of: "@")
        let user = at.map { String(spec[..<$0]) } ?? fallbackUser
        let name = (at.map { String(spec[spec.index(after: $0)...]) } ?? spec).lowercased()
        guard TailnetPairing.validUsername(user), !name.isEmpty,
              let peer = peers.first(where: { $0.name.lowercased() == name || $0.dnsName.lowercased() == name })
        else { return nil }
        return TailnetJumpHost(peer: peer, username: user)
    }
}

public enum TailnetPairing {
    /// Bind an SSH pairing document to its authenticated netmap peer. The
    /// returned link still requires the shared native credential importer.
    public static func pairingLink(from document: Data, peer: TailnetPeer) throws -> String {
        try PairingDocument.link(json: document, peer: peer)
    }

    /// Discovery runs an embedded node, but connections use the installed
    /// system Tailscale VPN. A cellular CGNAT address is not sufficient.
    public static func hasSystemTunnel() -> Bool { SystemTailnet.isInterfaceUp() }

    /// Authenticate SSH, locate existing phux and mint enrollment material.
    /// The returned HTTPS link must pass the shared Rust pairing parser before
    /// it is persisted or dialed. Never log it or remote command output.
    public static func bootstrap(
        peer: TailnetPeer, username: String, password: String? = nil,
        through jump: TailnetJumpHost? = nil,
        onBanner: @escaping @Sendable (String) -> Void = { _ in }
    ) async throws -> String {
        let target = try await validatedTarget(
            peer: peer, username: username,
            tunnelUp: hasSystemTunnel, resolve: SystemTailnet.resolve
        )
        var hop: SSHConnection?
        if let jump { hop = try await signIn(to: jump, onBanner: onBanner) }
        let shell: SSHConnection
        do {
            shell = try await SSHConnection.connect(
                to: target, password: password.flatMap { $0.isEmpty ? nil : $0 },
                hostKeys: policy(for: peer), via: hop,
                onBanner: checkBanner(peer: peer, password: password, onBanner)
            )
        } catch {
            await hop?.close()
            if let jump, case .unreachable? = error as? SSHFailure {
                throw TailnetPairingError.unreachableThroughJumpHost(jump.peer.name)
            }
            throw error
        }
        do {
            let link = try await pair(on: shell, peer: peer)
            await shell.close()
            try Task.checkCancellation()
            return link
        } catch {
            await shell.close()
            throw error
        }
    }

    /// The jump host's connection; every way it fails names it.
    private static func signIn(
        to jump: TailnetJumpHost, onBanner: @escaping @Sendable (String) -> Void
    ) async throws -> SSHConnection {
        do {
            let target = try await validatedTarget(
                peer: jump.peer, username: jump.username,
                tunnelUp: hasSystemTunnel, resolve: SystemTailnet.resolve
            )
            return try await SSHConnection.connect(
                to: target, password: jump.password.flatMap { $0.isEmpty ? nil : $0 },
                hostKeys: policy(for: jump.peer),
                onBanner: checkBanner(peer: jump.peer, password: jump.password, onBanner)
            )
        } catch let failure as SSHFailure {
            throw TailnetPairingError.jumpHost(jump.peer.name, failure)
        } catch is TailnetPairingError {
            throw TailnetPairingError.jumpHost(jump.peer.name, .unreachable("not on this tailnet"))
        }
    }

    /// `peer` as `peers` lists it now, so trying again compares with today's
    /// host keys. A computer that listed keys keeps them when the new list has
    /// none: without a key to compare, any key would pass.
    public static func current(_ peer: TailnetPeer, among peers: [TailnetPeer]) -> TailnetPeer {
        guard let now = peers.first(where: { $0.id == peer.id }),
              now.servesTailscaleSSH || !peer.servesTailscaleSSH else { return peer }
        return now
    }

    private static func policy(for peer: TailnetPeer) -> SSHHostKeyPolicy {
        peer.servesTailscaleSSH ? .pinned(peer.sshHostKeys) : .tailnetPeer
    }

    /// Only an authenticated netmap-pinned Tailscale SSH check URL reaches
    /// the UI, never arbitrary banner text/passwords.
    private static func checkBanner(
        peer: TailnetPeer, password: String?, _ onBanner: @escaping @Sendable (String) -> Void
    ) -> @Sendable (String) -> Void {
        { banner in
            guard peer.servesTailscaleSSH, let url = checkURL(in: banner, password: password) else { return }
            onBanner(url.absoluteString)
        }
    }

    static func validatedTarget(
        peer: TailnetPeer, username: String,
        tunnelUp: @Sendable () -> Bool,
        resolve: @Sendable (String) async -> [[UInt8]]
    ) async throws -> SSHTarget {
        guard validUsername(username) else { throw TailnetPairingError.invalidUsername }
        let address = try checkedAddress(peer)
        guard tunnelUp() else { throw TailnetPairingError.systemTunnelRequired }
        if !peer.servesTailscaleSSH {
            guard await reachesSameTailnet(peer, resolve: resolve) else {
                throw TailnetPairingError.otherTailnet
            }
        }
        try Task.checkCancellation()
        guard tunnelUp() else { throw TailnetPairingError.systemTunnelRequired }
        // Dial the netmap IP, not a second DNS lookup after validation.
        return SSHTarget(host: address, username: username)
    }

    static func checkedAddress(_ peer: TailnetPeer) throws -> String {
        guard peer.isPickable, let address = peer.address,
              let bytes = addressBytes(address), SystemTailnet.isTailnet(address: bytes)
        else { throw TailnetPairingError.invalidPeer }
        return address
    }

    private static func reachesSameTailnet(
        _ peer: TailnetPeer, resolve: @Sendable (String) async -> [[UInt8]]
    ) async -> Bool {
        guard SystemTailnet.isMagicDNSName(peer.dnsName.lowercased()),
              let wanted = peer.address.flatMap(addressBytes) else { return false }
        let answers = await resolve(peer.dnsName)
        let known = peer.addresses.compactMap(addressBytes)
        return answers.contains(wanted) && answers.allSatisfy(known.contains)
    }

    static func validUsername(_ name: String) -> Bool {
        guard !name.isEmpty, name.utf8.count <= 256 else { return false }
        let allowed = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789._-@\\")
        return name.unicodeScalars.allSatisfy(allowed.contains)
    }

    static func checkURL(in banner: String, password: String?) -> URL? {
        guard banner.utf8.count <= 8192 else { return nil }
        return banner.split(whereSeparator: \.isWhitespace).lazy.compactMap { part in
            checkCandidate(String(part), password: password)
        }.first
    }

    private static func checkCandidate(_ value: String, password: String?) -> URL? {
        guard let parts = URLComponents(string: value), isCheckOrigin(parts),
              parts.fragment == nil, parts.query == nil, parts.path.hasPrefix("/a/")
        else { return nil }
        // A broken server must not echo a supplied password into the UI.
        if let password, !password.isEmpty,
           (value.removingPercentEncoding ?? value).contains(password) { return nil }
        return parts.url
    }

    private static func isCheckOrigin(_ parts: URLComponents) -> Bool {
        parts.scheme == "https" && parts.host == "login.tailscale.com"
            && parts.user == nil && parts.password == nil && parts.port == nil
    }

    private static func pair(on shell: SSHConnection, peer: TailnetPeer) async throws -> String {
        try Task.checkCancellation()
        let found = try await shell.run("sh -s", stdin: PairingScripts.locate, timeout: .seconds(15))
        guard found.succeeded else { throw TailnetPairingError.phuxNotInstalled }
        guard let path = PairingScripts.answer(in: found.stdout)?.trimmingCharacters(in: .newlines),
              path.hasPrefix("/"), path.utf8.count <= 4096,
              !path.unicodeScalars.contains(where: CharacterSet.controlCharacters.contains)
        else { throw TailnetPairingError.phuxNotInstalled }
        try Task.checkCancellation()
        let paired = try await shell.run(
            "sh -s", stdin: PairingScripts.pair(phux: path, name: peer.name), timeout: .seconds(30)
        )
        guard paired.succeeded else { throw TailnetPairingError.pairFailed }
        guard let answer = PairingScripts.answer(in: paired.stdout) else {
            throw TailnetPairingError.invalidPairing
        }
        return try pairingLink(from: Data(answer.utf8), peer: peer)
    }

    static func addressBytes(_ host: String) -> [UInt8]? {
        SystemTailnet.ipv4(host) ?? SystemTailnet.ipv6(host)
    }
}

enum PairingScripts {
    static let marker = "@@rune-pairing-v1@@"

    // Noninteractive SSH often omits the user's package-manager PATH.
    // PHUX_LOCATE_ROOT is used only by disposable shell tests.
    static let locate = """
    umask 077
    root="${PHUX_LOCATE_ROOT-}"
    for p in "$(command -v phux 2>/dev/null)" "$HOME/.local/bin/phux" \
      "$root/opt/homebrew/bin/phux" "$root/usr/local/bin/phux" "$HOME/.cargo/bin/phux" \
      "$HOME/.nix-profile/bin/phux"; do
      if [ -n "$p" ] && [ -f "$p" ] && [ -x "$p" ]; then
        printf '%s\\n%s\\n' '\(marker)' "$p"
        exit 0
      fi
    done
    exit 127
    """

    static func pair(phux: String, name: String) -> String {
        "umask 077\nprintf '%s\\n' '\(marker)'\n"
            + "exec \(quote(phux)) pair --json --enroll --name \(quote(name))\n"
    }

    static func quote(_ value: String) -> String {
        "'" + value.replacingOccurrences(of: "'", with: "'\\''") + "'"
    }

    static func answer(in stdout: String) -> String? {
        guard stdout.utf8.count <= 262_144 else { return nil }
        let lines = stdout.split(separator: "\n", omittingEmptySubsequences: false)
        guard let last = lines.lastIndex(of: Substring(marker)) else { return nil }
        return lines[(last + 1)...].joined(separator: "\n")
    }
}
