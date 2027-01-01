import UIKit
import RuneTailnet

/// A tailnet owner is not an operating-system account. Remember only an
/// account that actually completed SSH; never guess it from an email address.
/// The password lives in the alert's field until it is handed over, and is
/// never stored or logged.
@MainActor
enum SSHAccountPrompt {
    private static let preference = "tailnet-ssh-accounts"
    private static let jumpPreference = "tailnet-ssh-jump-hosts"

    static func saved(for peer: TailnetPeer) -> String? {
        UserDefaults.standard.dictionary(forKey: preference)?[peer.id] as? String
    }

    static func remember(_ username: String, for peer: TailnetPeer) {
        var accounts = UserDefaults.standard.dictionary(forKey: preference) ?? [:]
        accounts[peer.id] = username
        UserDefaults.standard.set(accounts, forKey: preference)
    }

    /// The jump host set for `peer`, as typed: `account@machine` or `machine`.
    static func jumpHost(for peer: TailnetPeer) -> String? {
        UserDefaults.standard.dictionary(forKey: jumpPreference)?[peer.id] as? String
    }

    static func rememberJumpHost(_ spec: String?, for peer: TailnetPeer) {
        var hosts = UserDefaults.standard.dictionary(forKey: jumpPreference) ?? [:]
        hosts[peer.id] = spec
        UserDefaults.standard.set(hosts, forKey: jumpPreference)
    }

    /// Set or clear the computer `peer` is reached through. `save` gets the
    /// trimmed text, nil when it was cleared.
    static func jumpEditor(peer: TailnetPeer, current: String?,
                           save: @escaping (String?) -> Void) -> UIAlertController {
        let alert = UIAlertController.alert(title: "Jump host for \(peer.name)",
            message: "Phux signs in to this computer first and reaches \(peer.name) through it. Name a computer on your tailnet. Leave it empty to connect directly.")
        alert.addTextField { field in
            field.placeholder = "account@computer"
            field.text = current
            field.keyboardType = .URL
            field.autocapitalizationType = .none
            field.autocorrectionType = .no
            field.accessibilityIdentifier = "ssh-jump-host"
        }
        alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
        let done = UIAlertAction(title: "Save", style: .default) { [weak alert] _ in
            let spec = name(alert?.textFields?.first)
            save(spec.isEmpty ? nil : spec)
        }
        alert.addAction(done)
        alert.preferredAction = done
        return alert
    }

    /// `confirm` gets the account, the computer's password and the jump
    /// host's password; a password is asked only where Tailscale SSH does
    /// not sign in for it.
    static func make(peer: TailnetPeer, username: String?, jump: TailnetPeer? = nil,
                     confirm: @escaping (String, String?, String?) -> Void) -> UIAlertController {
        var guidance = peer.servesTailscaleSSH
            ? "Enter your account name on this computer. Tailscale handles the sign-in."
            : "Use this computer's own login name and password, not your Tailscale or Apple ID sign-in. Phux uses them once to get a pairing code."
        if let jump { guidance += " Phux reaches it through \(jump.name)." }
        let alert = UIAlertController.alert(title: "Sign in to \(peer.name)", message: guidance)
        let submit = UIAlertAction(title: "Get Pairing Code", style: .default) { [weak alert] _ in
            let fields = alert?.textFields ?? []
            let user = name(fields.first)
            let password = fields.first { $0.accessibilityIdentifier == "ssh-computer-password" }?.text
            let jumpPassword = fields.first { $0.accessibilityIdentifier == "ssh-jump-password" }?.text
            fields.forEach { $0.text = nil }
            confirm(user, password, jumpPassword)
        }
        alert.addTextField { [weak submit] field in
            field.placeholder = "Account name (whoami)"
            field.text = username
            field.textContentType = .username
            field.autocapitalizationType = .none
            field.autocorrectionType = .no
            field.accessibilityIdentifier = "ssh-computer-account"
            // A blank name can only fail; do not offer to send it.
            field.addAction(UIAction { [weak submit, weak field] _ in
                submit?.isEnabled = !name(field).isEmpty
            }, for: .editingChanged)
            submit?.isEnabled = !name(field).isEmpty
        }
        if !peer.servesTailscaleSSH {
            alert.addTextField { field in
                field.placeholder = "Computer login password"
                field.isSecureTextEntry = true
                field.textContentType = .password
                field.accessibilityIdentifier = "ssh-computer-password"
            }
        }
        if let jump, !jump.servesTailscaleSSH {
            alert.addTextField { field in
                field.placeholder = "\(jump.name) password"
                field.isSecureTextEntry = true
                field.textContentType = .password
                field.accessibilityIdentifier = "ssh-jump-password"
            }
        }
        alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
        alert.addAction(submit)
        alert.preferredAction = submit
        return alert
    }

    private static func name(_ field: UITextField?) -> String {
        (field?.text ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// Without `retry` (no sign-in Rune can make would help) it offers no
    /// Try Again, so no password field follows. `copy` is what Copy
    /// Fingerprints puts on the clipboard; with it, trying again is not the
    /// button that stands out, since something else may have answered.
    static func failure(peer: TailnetPeer, message: String, copy: String? = nil, retry: (() -> Void)?,
                        back: @escaping () -> Void) -> UIAlertController {
        let alert = UIAlertController.alert(title: "Couldn't get a code from \(peer.name)", message: message)
        let again = retry.map { retry in UIAlertAction(title: "Try Again", style: .default) { _ in retry() } }
        if let again { alert.addAction(again) }
        if let copy {
            alert.addAction(UIAlertAction(title: "Copy Fingerprints", style: .default) { _ in
                UIPasteboard.general.string = copy
            })
        }
        let instead = UIAlertAction(title: "Scan or Paste Instead", style: .default) { _ in back() }
        alert.addAction(instead)
        // Staying put is a choice too: the list still explains what failed.
        alert.addAction(UIAlertAction(title: "OK", style: .cancel))
        alert.preferredAction = copy == nil ? again ?? instead : instead
        return alert
    }
}
