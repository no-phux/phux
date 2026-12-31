import CryptoKit
import Foundation

/// A refused host key beside the keys the tailnet lists, as public
/// fingerprints in the form `ssh-keygen -l` prints. It only reports: nothing
/// here can accept a key.
public struct HostKeyMismatch: Sendable, Equatable {
    public struct Key: Sendable, Equatable {
        /// `ED25519`, `ECDSA` or `RSA`: never text that came from outside.
        public let type: String
        /// `SHA256:` and the unpadded base64 digest.
        public let fingerprint: String

        /// Reads `<algorithm> <base64> [comment]`; nil for a type SSH hosts
        /// don't use, or for a key that doesn't decode.
        init?(openSSH: String) {
            let fields = openSSH.split(separator: " ", omittingEmptySubsequences: true)
            guard fields.count >= 2, let blob = Data(base64Encoded: String(fields[1])) else { return nil }
            switch fields[0] {
            case "ssh-ed25519": type = "ED25519"
            case "ssh-rsa": type = "RSA"
            case let name where name.hasPrefix("ecdsa-sha2-nistp"): type = "ECDSA"
            default: return nil
            }
            let digest = Data(SHA256.hash(data: blob)).base64EncodedString()
            fingerprint = "SHA256:" + digest.trimmingCharacters(in: CharacterSet(charactersIn: "="))
        }

        var line: String { "\(type) \(fingerprint)" }
    }

    /// The key the computer showed.
    public let presented: Key?
    /// The keys the tailnet lists for it.
    public let listed: [Key]

    init(presented: String, listed: [String]) {
        self.presented = Key(openSSH: presented)
        self.listed = listed.compactMap(Key.init(openSSH:))
    }

    /// The keys `error` carries, from the computer or its jump host.
    public static func of(_ error: any Error) -> HostKeyMismatch? {
        switch error {
        case let SSHFailure.hostKeyMismatch(keys), let TailnetPairingError.jumpHost(_, .hostKeyMismatch(keys)): keys
        default: nil
        }
    }

    /// Both sides, for the alert and for Copy.
    public var fingerprints: String {
        let shown = presented?.line ?? "a key Phux can't read"
        let known = listed.isEmpty ? "no key Phux can read" : listed.map(\.line).joined(separator: "\n")
        return "Key shown now:\n\(shown)\n\nKeys your tailnet lists:\n\(known)"
    }

    /// What happened and what to do, naming the computer as `subject`.
    func explanation(of subject: String) -> String {
        let file = "/etc/ssh/ssh_host_\((presented?.type ?? "ED25519").lowercased())_key.pub"
        return """
        The SSH host key of \(subject) is not one your tailnet lists, so Phux did not sign in. \
        Something else may have answered: check before you try again.

        \(fingerprints)

        To check, run this on the computer itself, not over SSH:
        ssh-keygen -lf \(file)

        If it prints the key shown now, the tailnet's list is old: restart Tailscale on that computer, then try again. \
        If it prints another key, don't sign in.
        """
    }
}
