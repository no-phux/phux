import Foundation
import NIOCore
import NIOPosix
import NIOSSH

// The phone's one SSH use (ADR-0065): log in to a computer on the person's
// tailnet and run the POSIX scripts that locate and pair existing phux there.
// Exec only — no PTY, no shell, no forwarding — over SwiftNIO SSH. A
// connection may run through one jump host, as `ssh -J` does: a direct-tcpip
// channel on the jump host's connection carries the second handshake.
//
// Authentication tries `none` first, which is how Tailscale SSH admits a
// tailnet identity, then the password the person typed, if any. A
// Tailscale SSH "check" policy holds `none` open behind a banner naming a
// login URL; the banner reaches the caller so it can show that URL.

/// Who to log in as and where.
struct SSHTarget: Sendable, Equatable {
    public var host: String
    public var port: Int
    public var username: String

    public init(host: String, port: Int = 22, username: String) {
        self.host = host
        self.port = port
        self.username = username
    }
}

/// Which host keys the session accepts.
enum SSHHostKeyPolicy: Sendable, Equatable {
    /// Only these OpenSSH-format keys (`ssh-ed25519 AAAA…`), as the tailnet's
    /// own map reports them for a Tailscale SSH node.
    case pinned([String])
    /// Any key: the address is a tailnet node reached through this phone's
    /// WireGuard tunnel, which already authenticated the peer's node key.
    case tailnetPeer
}

/// What one remote command produced.
struct SSHCommandResult: Sendable, Equatable {
    public var exitStatus: Int?
    public var stdout: String
    public var stderr: String

    public init(exitStatus: Int?, stdout: String, stderr: String) {
        self.exitStatus = exitStatus
        self.stdout = stdout
        self.stderr = stderr
    }

    public var succeeded: Bool { exitStatus == 0 }
}

/// Why an SSH session did not run a command.
public enum SSHFailure: Error, Sendable, Equatable, LocalizedError {
    /// Nothing answered at the address (refused, unreachable, timed out).
    case unreachable(String)
    /// The host key matched none the tailnet reported for this computer.
    case hostKeyMismatch(HostKeyMismatch)
    /// Every method was tried and refused. `passwordAccepted` says whether
    /// the server, when last asked, would take a password. When it would
    /// not, it wants a step this client can't answer: keyboard-interactive
    /// (a one-time code, or a password asked through PAM), or a second
    /// factor after an accepted password.
    case authenticationFailed(passwordAccepted: Bool)
    /// The server takes a key and no password: key sign-in, which Rune
    /// doesn't do (phones hold no SSH key), so no password can help.
    case keyOnly
    /// The server refused to run the command, or closed mid-command.
    case commandRefused
    /// No answer before the deadline.
    case timedOut
    case outputTooLarge

    public var errorDescription: String? {
        switch self {
        case .unreachable: "SSH could not reach this computer. Check Tailscale and Remote Login."
        case let .hostKeyMismatch(keys): keys.explanation(of: "this computer")
        case .authenticationFailed(passwordAccepted: true): "SSH requires the computer account password."
        case .authenticationFailed(passwordAccepted: false): "This computer asks for a sign-in step Phux can't answer yet, such as a one-time code."
        case .keyOnly: "This computer accepts only SSH key sign-in, which Phux doesn't do."
        case .commandRefused: "SSH could not run the pairing command."
        case .timedOut: "SSH pairing timed out. Try again."
        case .outputTooLarge: "The remote command returned too much output."
        }
    }
}

/// A live, authenticated SSH connection.
final class SSHConnection: Sendable {
    private let channel: any Channel
    /// The jump host this connection runs through; closed with it.
    private let hop: SSHConnection?

    private init(channel: any Channel, hop: SSHConnection?) {
        self.channel = channel
        self.hop = hop
    }

    /// Connect and authenticate. `onBanner` receives any banner the server
    /// sends while authenticating (Tailscale SSH's check-mode login URL).
    /// With `hop`, `target` is dialed from that connection, which the new
    /// one then owns; on failure the caller still owns and closes it.
    public static func connect(
        to target: SSHTarget,
        password: String?,
        hostKeys: SSHHostKeyPolicy,
        via hop: SSHConnection? = nil,
        authenticationTimeout: TimeAmount = .seconds(180),
        onBanner: @escaping @Sendable (String) -> Void = { _ in }
    ) async throws -> SSHConnection {
        let group = MultiThreadedEventLoopGroup.singleton
        let authenticated = group.next().makePromise(of: Void.self)
        let userAuth = OfferingUserAuth(username: target.username, password: password)
        let serverAuth = HostKeyCheck(policy: hostKeys)
        let attempt = SSHAttempt()
        let initialize: @Sendable (any Channel) -> EventLoopFuture<Void> = { channel in
            attempt.store(channel)
            return channel.eventLoop.makeCompletedFuture {
                let ssh = NIOSSHHandler(
                    role: .client(.init(
                        userAuthDelegate: userAuth,
                        serverAuthDelegate: serverAuth
                    )),
                    allocator: channel.allocator,
                    inboundChildChannelInitializer: nil
                )
                try channel.pipeline.syncOperations.addHandler(ssh)
                try channel.pipeline.syncOperations.addHandler(
                    AuthenticationWatch(
                        authenticated: authenticated, onBanner: onBanner,
                        failure: { serverAuth.rejected.map(SSHFailure.hostKeyMismatch) ?? userAuth.failure }
                    )
                )
            }
        }

        let channel: any Channel
        do {
            channel = try await withTaskCancellationHandler {
                try Task.checkCancellation()
                if let hop { return try await hop.tunnel(to: target, initialize) }
                return try await ClientBootstrap(group: group)
                    .connectTimeout(.seconds(10))
                    .channelOption(.socketOption(.tcp_nodelay), value: 1)
                    .channelInitializer(initialize)
                    .connect(host: target.host, port: target.port).get()
            } onCancel: {
                attempt.cancel()
                hop?.channel.close(promise: nil)
            }
        } catch {
            authenticated.fail(error)
            if Task.isCancelled { throw CancellationError() }
            throw SSHFailure.unreachable("connection failed")
        }
        let deadline = channel.eventLoop.scheduleTask(in: authenticationTimeout) {
            authenticated.fail(SSHFailure.timedOut)
        }
        do {
            // A cancelled setup (the sheet closed) stops waiting at once,
            // including on a Tailscale SSH check nobody will confirm.
            try await withTaskCancellationHandler {
                try await authenticated.futureResult.get()
            } onCancel: {
                authenticated.fail(CancellationError())
            }
            deadline.cancel()
        } catch {
            deadline.cancel()
            try? await channel.close()
            if error is CancellationError { throw error }
            throw error as? SSHFailure ?? userAuth.failure
        }
        return SSHConnection(channel: channel, hop: hop)
    }

    /// A direct-tcpip channel to `target`, carrying raw bytes for the SSH
    /// handler `initialize` installs on it. Fails when the far side refuses
    /// or cannot reach `target`, or after the same 10 seconds a dial gets.
    private func tunnel(
        to target: SSHTarget,
        _ initialize: @escaping @Sendable (any Channel) -> EventLoopFuture<Void>
    ) async throws -> any Channel {
        let opened = channel.eventLoop.makePromise(of: (any Channel).self)
        let request = try SSHChannelType.DirectTCPIP(
            targetHost: target.host, targetPort: target.port,
            originatorAddress: SocketAddress(ipAddress: "127.0.0.1", port: 0)
        )
        channel.pipeline.handler(type: NIOSSHHandler.self).whenComplete { lookup in
            switch lookup {
            case let .failure(error):
                opened.fail(error)
            case let .success(ssh):
                ssh.createChannel(opened, channelType: .directTCPIP(request)) { child, _ in
                    child.eventLoop.makeCompletedFuture {
                        try child.pipeline.syncOperations.addHandler(TunnelBytes())
                    }.flatMap { initialize(child) }
                }
            }
        }
        let deadline = channel.eventLoop.scheduleTask(in: .seconds(10)) {
            opened.fail(SSHFailure.unreachable("the jump host did not open a channel"))
        }
        defer { deadline.cancel() }
        return try await opened.futureResult.get()
    }

    /// Run `command` (handed to the login shell, as `ssh host command` is),
    /// writing `stdin` to it and closing its input. Output is decoded as UTF-8.
    public func run(
        _ command: String,
        stdin: String? = nil,
        timeout: TimeAmount = .seconds(300)
    ) async throws -> SSHCommandResult {
        let eventLoop = channel.eventLoop
        let result = eventLoop.makePromise(of: SSHCommandResult.self)
        let channelReady = eventLoop.makePromise(of: (any Channel).self)
        channelReady.futureResult.whenFailure { result.fail($0) }
        let input = stdin
        channel.pipeline.handler(type: NIOSSHHandler.self).whenComplete { lookup in
            switch lookup {
            case let .failure(error):
                channelReady.fail(error)
            case let .success(ssh):
                ssh.createChannel(channelReady, channelType: .session) { child, type in
                    guard type == .session else {
                        return child.eventLoop.makeFailedFuture(SSHFailure.commandRefused)
                    }
                    return child.eventLoop.makeCompletedFuture {
                        try child.pipeline.syncOperations.addHandler(
                            ExecHandler(command: command, stdin: input, result: result)
                        )
                    }
                }
            }
        }
        let parent = channel
        let deadline = eventLoop.scheduleTask(in: timeout) {
            channelReady.fail(SSHFailure.timedOut)
            result.fail(SSHFailure.timedOut)
            parent.close(promise: nil)
        }
        defer { deadline.cancel() }
        return try await withTaskCancellationHandler {
            _ = try await channelReady.futureResult.get()
            return try await result.futureResult.get()
        } onCancel: {
            channelReady.fail(CancellationError())
            result.fail(CancellationError())
            parent.close(promise: nil)
        }
    }

    public func close() async {
        try? await channel.close()
        await hop?.close()
    }
}

/// Cancellation can arrive before ClientBootstrap has created its channel.
/// This lock covers only publication of that handle; all I/O stays on NIO.
private final class SSHAttempt: @unchecked Sendable {
    private let lock = NSLock()
    private var channel: (any Channel)?
    private var cancelled = false

    func store(_ channel: any Channel) {
        lock.lock()
        self.channel = channel
        let close = cancelled
        lock.unlock()
        if close { channel.close(promise: nil) }
    }

    func cancel() {
        lock.lock()
        cancelled = true
        let channel = channel
        lock.unlock()
        channel?.close(promise: nil)
    }
}

// MARK: - Delegates and handlers

/// Offers `none`, then the password when the server takes one. Lives on the
/// connection's event loop; NIOSSH calls it only there.
private final class OfferingUserAuth: NIOSSHClientUserAuthenticationDelegate, @unchecked Sendable {
    typealias Offer = NIOSSHUserAuthenticationOffer

    private let username: String
    private var password: String?
    private var offeredNone = false
    /// Whether the server, answering `none`, listed `password`. NIOSSH's
    /// first call passes every method before the server has said anything,
    /// so only later calls carry its answer. NIOSSH 0.15 drops
    /// `keyboard-interactive` from the list and hides partial success, so a
    /// list without `password`, including one after the password, means a
    /// step Rune can't answer.
    private(set) var passwordAccepted = false
    /// Whether that answer listed `publickey` without `password`. A
    /// `keyboard-interactive` NIOSSH dropped may stand beside it; Rune can't
    /// answer that either.
    private var keyOnly = false

    init(username: String, password: String?) {
        self.username = username
        self.password = password
    }

    /// Why the session ended before authenticating: refused, once a login
    /// was offered; otherwise the handshake itself failed.
    var failure: SSHFailure {
        guard offeredNone else { return .unreachable("the SSH handshake failed") }
        return keyOnly ? .keyOnly : .authenticationFailed(passwordAccepted: passwordAccepted)
    }

    func nextAuthenticationType(
        availableMethods: NIOSSHAvailableUserAuthenticationMethods,
        nextChallengePromise: EventLoopPromise<NIOSSHUserAuthenticationOffer?>
    ) {
        if offeredNone {
            passwordAccepted = availableMethods.contains(.password)
            keyOnly = availableMethods.contains(.publicKey) && !passwordAccepted
        }
        if !offeredNone {
            offeredNone = true
            nextChallengePromise.succeed(offer(.none))
            return
        }
        if let password, availableMethods.contains(.password) {
            self.password = nil
            nextChallengePromise.succeed(offer(.password(.init(password: password))))
            return
        }
        nextChallengePromise.fail(failure)
    }

    private func offer(_ offer: Offer.Offer) -> Offer {
        Offer(username: username, serviceName: "", offer: offer)
    }
}

/// Applies an ``SSHHostKeyPolicy`` and remembers the keys of a rejection.
private final class HostKeyCheck: NIOSSHClientServerAuthenticationDelegate, @unchecked Sendable {
    private let policy: SSHHostKeyPolicy
    private(set) var rejected: HostKeyMismatch?

    init(policy: SSHHostKeyPolicy) {
        self.policy = policy
    }

    func validateHostKey(
        hostKey: NIOSSHPublicKey,
        validationCompletePromise: EventLoopPromise<Void>
    ) {
        let presented = String(openSSHPublicKey: hostKey)
        if case let .pinned(keys) = policy, !SSHHostKeyPolicyCheck.accepts(presented, policy: policy) {
            let mismatch = HostKeyMismatch(presented: presented, listed: keys)
            rejected = mismatch
            validationCompletePromise.fail(SSHFailure.hostKeyMismatch(mismatch))
            return
        }
        validationCompletePromise.succeed(())
    }
}

/// The pure host-key rule, testable without a server.
enum SSHHostKeyPolicyCheck {
    /// Whether `presented` (`<algorithm> <base64>`) satisfies `policy`.
    /// Pinned keys compare on algorithm and key, ignoring any comment.
    static func accepts(_ presented: String, policy: SSHHostKeyPolicy) -> Bool {
        switch policy {
        case .tailnetPeer:
            return true
        case let .pinned(keys):
            let wanted = keyIdentity(presented)
            return wanted != nil && keys.contains { keyIdentity($0) == wanted }
        }
    }

    private static func keyIdentity(_ openSSH: String) -> String? {
        let fields = openSSH.split(separator: " ", omittingEmptySubsequences: true)
        guard fields.count >= 2 else { return nil }
        return "\(fields[0]) \(fields[1])"
    }
}

/// Carries a direct-tcpip channel's data as the plain bytes an SSH handler
/// reads and writes.
private final class TunnelBytes: ChannelDuplexHandler, Sendable {
    typealias InboundIn = SSHChannelData
    typealias InboundOut = ByteBuffer
    typealias OutboundIn = ByteBuffer
    typealias OutboundOut = SSHChannelData

    func channelRead(context: ChannelHandlerContext, data: NIOAny) {
        let message = unwrapInboundIn(data)
        guard message.type == .channel, case let .byteBuffer(bytes) = message.data else { return }
        context.fireChannelRead(wrapInboundOut(bytes))
    }

    func write(context: ChannelHandlerContext, data: NIOAny, promise: EventLoopPromise<Void>?) {
        let bytes = SSHChannelData(type: .channel, data: .byteBuffer(unwrapOutboundIn(data)))
        context.write(wrapOutboundOut(bytes), promise: promise)
    }
}

/// Completes `authenticated` on success, fails it when the connection
/// errors or closes first, and relays banners.
private final class AuthenticationWatch: ChannelInboundHandler, @unchecked Sendable {
    typealias InboundIn = Any

    private let authenticated: EventLoopPromise<Void>
    private let onBanner: @Sendable (String) -> Void
    private let failure: () -> SSHFailure

    init(
        authenticated: EventLoopPromise<Void>,
        onBanner: @escaping @Sendable (String) -> Void,
        failure: @escaping () -> SSHFailure
    ) {
        self.authenticated = authenticated
        self.onBanner = onBanner
        self.failure = failure
    }

    func userInboundEventTriggered(context: ChannelHandlerContext, event: Any) {
        switch event {
        case is UserAuthSuccessEvent:
            authenticated.succeed(())
        case let banner as NIOUserAuthBannerEvent:
            onBanner(banner.message)
        default:
            context.fireUserInboundEventTriggered(event)
        }
    }

    func errorCaught(context: ChannelHandlerContext, error: any Error) {
        authenticated.fail(error as? SSHFailure ?? failure())
        context.close(promise: nil)
    }

    func channelInactive(context: ChannelHandlerContext) {
        authenticated.fail(failure())
        context.fireChannelInactive()
    }
}
