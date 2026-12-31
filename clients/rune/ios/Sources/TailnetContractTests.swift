import UIKit
import RuneTailnet

#if targetEnvironment(simulator)
/// Tailnet setup's part of the pairing contract: accounts, failures and the
/// SSH producer's link.
@MainActor
extension PairingContractTests {
    static func tailnetProducerImport() throws {
        let peer = TailnetPeer(id: "producer-fixture", name: "My Mac", dnsName: "computer.example.ts.net",
            platform: .macOS, online: true, address: "100.64.1.2")
        var document: [String: Any] = ["schema_version": 1, "token": String(repeating: "d", count: 64),
            "cert_fingerprint": String(repeating: "a", count: 64),
            "ca_fingerprint": "sha256:" + String(repeating: "b", count: 64),
            "enrollment_ticket": String(repeating: "c", count: 64), "quic_addr": "0.0.0.0:8788",
            "connect_link": link.replacingOccurrences(of: "computer.example", with: peer.dnsName)]
        for hasWebSocket in [true, false] {
            if !hasWebSocket { document.removeValue(forKey: "connect_link") }
            let emitted = try TailnetPairing.pairingLink(from: JSONSerialization.data(withJSONObject: document), peer: peer)
            let imported = try PairingInvite(link: emitted) // Actual Swift producer -> C -> Rust consumer.
            try require(imported.configuration["endpoint"] as? String == "quic://100.64.1.2:8788",
                        "the exact tailnet pairing output must import without a WebSocket fallback")
            try require(imported.ticket == String(repeating: "c", count: 64), "producer/consumer preserves the one-use ticket")
        }
    }

    static func tailnetAccountsAndFailures() throws {
        var peer = TailnetPeer(id: "account-fixture", name: "Computer", dnsName: "computer.example.ts.net",
            platform: .macOS, online: true, address: "100.64.1.2", owner: "not-a-local-account@example.com")
        let fresh = SSHAccountPrompt.make(peer: peer, username: nil) { _, _, _ in }
        try require(fresh.textFields?.first?.text?.isEmpty != false, "never infer a computer account from a Tailscale email")
        try require(fresh.message?.contains("not your Tailscale") == true, "explain which account/password are needed")
        try require(fresh.textFields?.last?.isSecureTextEntry == true, "ordinary SSH password entry is protected")
        try require(fresh.actions.last?.isEnabled == false && fresh.preferredAction === fresh.actions.last,
                    "a blank account name cannot be sent")
        fresh.textFields?.first?.text = "local-user"
        fresh.textFields?.first?.sendActions(for: .editingChanged)
        try require(fresh.actions.last?.isEnabled == true, "typing an account name enables the request")
        let retry = SSHAccountPrompt.make(peer: peer, username: "local-user") { _, _, _ in }
        try require(retry.textFields?.first?.text == "local-user" && retry.actions.last?.isEnabled == true,
                    "retry retains the explicit account name")
        try require(retry.textFields?.last?.text?.isEmpty != false, "retry never retains a password")
        let bastion = TailnetPeer(id: "bastion-fixture", name: "bastion", dnsName: "bastion.example.ts.net",
            platform: .linux, online: true, address: "100.64.1.9")
        let jumped = SSHAccountPrompt.make(peer: peer, username: "local-user", jump: bastion) { _, _, _ in }
        try require(jumped.message?.contains("through bastion") == true, "the prompt names the jump host")
        try require(jumped.textFields?.map(\.accessibilityIdentifier) == ["ssh-computer-account", "ssh-computer-password", "ssh-jump-password"]
                    && jumped.textFields?.last?.isSecureTextEntry == true, "a jump host without Tailscale SSH gets its own protected password")
        let editor = SSHAccountPrompt.jumpEditor(peer: peer, current: "ops@bastion") { _ in }
        try require(editor.textFields?.first?.text == "ops@bastion" && editor.actions.map(\.title) == ["Cancel", "Save"],
                    "the jump host editor shows what is set and can clear it")
        peer.sshHostKeys = ["ssh-ed25519 fixture"]
        let pinned = SSHAccountPrompt.make(peer: peer, username: nil) { _, _, _ in }
        try require(pinned.textFields?.count == 1, "Tailscale SSH does not ask for a computer password")
        let failure = SSHAccountPrompt.failure(peer: peer, message: "safe", retry: {}, back: {})
        try require(failure.actions.map(\.title) == ["Try Again", "Scan or Paste Instead", "OK"]
                    && failure.actions.last?.style == .cancel, "a failed login can be retried, routed around or simply read")
        let error = SSHFailure.authenticationFailed(passwordAccepted: true)
        try require(OnboardingStatus.code(error) == "ssh_authentication", "diagnose authentication separately from discovery")
        try require(OnboardingStatus.code(SSHFailure.unreachable("SECRET-CREDENTIAL")) == "ssh_unreachable", "diagnostics never persist raw errors")
        try require(TailscaleSetupController.pairingFailure(TailnetPairingError.jumpHost("bastion", .unreachable("SECRET-CREDENTIAL"))).contains("jump host bastion")
                    && TailscaleSetupController.pairingFailure(TailnetPairingError.unreachableThroughJumpHost("bastion")).contains("jump host bastion"),
                    "a jump host failure names the jump host")
        try require(OnboardingStatus.code(TailnetPairingError.jumpHost("bastion", .timedOut)) == "jump_ssh_timeout",
                    "diagnose the jump host separately from the computer")
        try require(TailscaleSetupController.pairingFailure(error).contains("local account"), "authentication errors name the correct credential")
        try require(TailscaleSetupController.pairingFailure(SSHFailure.authenticationFailed(passwordAccepted: false)).contains("Tailscale SSH"),
                    "a sign-in step Phux can't answer points at what works")
        for keyOnly in [SSHFailure.keyOnly, TailnetPairingError.jumpHost("bastion", .keyOnly)] as [Error] {
            let words = TailscaleSetupController.pairingFailure(keyOnly)
            try require(words.contains("key sign-in") && words.contains(pairCommand) && !words.contains("password")
                        && TailscaleSetupController.needsKeySignIn(keyOnly),
                        "a key-only machine points at \(pairCommand), not at a password")
            try require(words.contains("Phux") && !words.contains("Rune"), "the alert calls the app Phux: \(words)")
        }
        try require(TailscaleSetupController.pairingFailure(TailnetPairingError.jumpHost("bastion", .keyOnly)).contains("jump host bastion"),
                    "a key-only jump host is named")
        try require(OnboardingStatus.code(TailnetPairingError.jumpHost("bastion", .keyOnly)) == "jump_ssh_key_only",
                    "diagnose key-only sign-in apart from a refused password")
        try require(!TailscaleSetupController.needsKeySignIn(error)
                    && TailscaleSetupController.pairingFailure(TailnetPairingError.jumpHost("bastion", .authenticationFailed(passwordAccepted: true))).contains("refused"),
                    "a refused password keeps its retry and its words")
        let keyOnlyFailure = SSHAccountPrompt.failure(peer: peer, message: "safe", retry: nil, back: {})
        try require(keyOnlyFailure.actions.map(\.title) == ["Scan or Paste Instead", "OK"]
                    && keyOnlyFailure.preferredAction === keyOnlyFailure.actions.first,
                    "a key-only machine offers no password retry")
        let changedKey = SSHAccountPrompt.failure(peer: peer, message: "safe", copy: "fingerprints", retry: {}, back: {})
        try require(changedKey.actions.map(\.title) == ["Try Again", "Copy Fingerprints", "Scan or Paste Instead", "OK"],
                    "a refused host key can be copied, and is tried again only by a tap")
        try require(changedKey.preferredAction?.title == "Scan or Paste Instead", "trying a refused host key again does not stand out")
        let print = "SHA256:" + String(repeating: "a", count: 43)
        let shown = SSHAccountPrompt.failure(peer: peer, message: "Key: \(print)", copy: print, retry: {}, back: {}).message
        try require(shown == "Key: " + print.map(String.init).joined(separator: "\u{200B}"), "a fingerprint breaks without a hyphen")
        OnboardingStatus.record(.failed, peer: peer, failure: SSHFailure.unreachable("SECRET-CREDENTIAL"))
        let documents = try FileManager.default.url(for: .documentDirectory, in: .userDomainMask, appropriateFor: nil, create: false)
        let bytes = try Data(contentsOf: documents.appendingPathComponent("rune-onboarding-status.json"))
        let report = try JSONSerialization.jsonObject(with: bytes) as? [String: Any]
        try require(report?["failure"] as? String == "ssh_unreachable", "support evidence contains the typed failure code")
        try require(Set(report?.keys.map { $0 } ?? []) == ["schema", "phase", "peer", "time", "failure"], "support evidence is a strict public-field whitelist")
        try require(!String(decoding: bytes, as: UTF8.self).contains("SECRET-CREDENTIAL"), "raw errors never reach support evidence")
    }
}
#endif
