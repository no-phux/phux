import XCTest
@testable import RuneTailnet

/// The words and fingerprints of a refused host key. The expected
/// fingerprints are what `ssh-keygen -lf` prints for these throwaway keys.
final class HostKeyMismatchTests: XCTestCase {
    private let ed25519 = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEHm93w0hjrLRQF0DrOd9ysuXtlAsEp2pobjbr7PNI8A"
    private let ecdsa = "ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBESWzv9eMpZuu7FzLbEQFCGr7bPMaMd4LItq/eZM9B9DYS/+76YKSrNJ/IKWtRQ99bsbGdvrobcwgv+1X3imZCc="
    private let ed25519Line = "ED25519 SHA256:MIG+ZG2nseKjI/VMnQoC29OHGXPipCUy5JmmcGABsWY"
    private let ecdsaLine = "ECDSA SHA256:/hdf7U7JPjWnhR3UihmO/+Mb8J3wi7Hm3tpe8t3rkJQ"

    func testBothFingerprintsAndTheNextStepAreShown() {
        let keys = HostKeyMismatch(presented: ed25519, listed: [ecdsa + " a comment"])
        XCTAssertEqual(keys.fingerprints,
                       "Key shown now:\n\(ed25519Line)\n\nKeys your tailnet lists:\n\(ecdsaLine)")
        let direct = SSHFailure.hostKeyMismatch(keys)
        let jumped = TailnetPairingError.jumpHost("bastion", .hostKeyMismatch(keys))
        XCTAssertNil(HostKeyMismatch.of(SSHFailure.timedOut))
        for error in [direct, jumped] as [any Error] {
            let words = error.localizedDescription
            XCTAssertEqual(HostKeyMismatch.of(error), keys)
            XCTAssertTrue(words.contains(keys.fingerprints), words)
            XCTAssertTrue(words.contains("ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub"), words)
        }
        XCTAssertTrue(jumped.localizedDescription.contains("the jump host bastion"))
    }

    func testTheCommandNamesTheFileOfTheKeyShown() {
        let words = HostKeyMismatch(presented: ecdsa, listed: [ed25519]).explanation(of: "this computer")
        XCTAssertTrue(words.contains("ssh-keygen -lf /etc/ssh/ssh_host_ecdsa_key.pub"), words)
    }

    func testTextThatIsNoKeyIsNotShown() {
        let keys = HostKeyMismatch(presented: ed25519, listed: ["ssh-ed25519 not-base64!", "SECRET AAAA", ""])
        XCTAssertEqual(keys.listed, [])
        XCTAssertTrue(keys.fingerprints.contains("no key Phux can read"))
        XCTAssertFalse(keys.fingerprints.contains("SECRET"))
    }

    /// Trying again reads today's list, but never goes from a listed key to none.
    func testTryingAgainUsesTodaysKeysAndKeepsThemWhenTheListIsEmpty() {
        func peer(_ keys: [String]) -> TailnetPeer {
            TailnetPeer(id: "one", name: "studio", dnsName: "studio.example.ts.net", platform: .linux,
                        online: true, address: "100.64.1.2", sshHostKeys: keys)
        }
        let old = peer([ed25519])
        XCTAssertEqual(TailnetPairing.current(old, among: [peer([ecdsa])]).sshHostKeys, [ecdsa])
        XCTAssertEqual(TailnetPairing.current(old, among: [peer([])]).sshHostKeys, [ed25519])
        XCTAssertEqual(TailnetPairing.current(old, among: []).sshHostKeys, [ed25519])
        XCTAssertEqual(TailnetPairing.current(peer([]), among: [old]).sshHostKeys, [ed25519])
    }
}
