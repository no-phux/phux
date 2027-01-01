# Connect your iPhone

Start with a computer running phux and a paired QUIC listener.
See [remote setup](../../../../docs/remote.md) for server configuration.

## Pair with a QR code or link

1. On the computer, run `phux pair --enroll`. Keep the one-use link private.
2. In the [iPhone app](../README.md), choose **Scan pairing QR** or
   **Paste pairing link**. Paste works without camera access.
3. Check the computer name and address. Tap **Pair & Connect** only if
   you recognize both. **Cancel** leaves existing connections unchanged.

Open **Change computer** to switch between saved computers. Swipe a row
to forget it. If you already have credentials, **Advanced setup** lets you
enter them and choose **Enroll & Connect**.

## Find with Tailscale

Connect the Tailscale app on your phone to the same tailnet as the computer.
Then choose **Find with Tailscale** in phux and sign in. Both steps matter:

```text
phux discovery  ──→  tailnet directory  ──→  list of computers
Tailscale VPN   ──→  selected computer  ──→  SSH, pairing and panes
```

Choose an online Mac or Linux machine. Enter **your local account name on
that computer**. Tailscale SSH may ask for a browser check. For ordinary
SSH, use the computer's login password, never your Apple ID or phone passcode.
The app remembers successful account names and discards passwords.

SSH requests `phux pair --json --enroll` from the running server. It cannot
install, upgrade or start phux. Review the result just as you would a QR code.

Discovery adds a separate node subject to device approval, access rules and
device limits. It runs while the picker is open. **Sign out of discovery**
leaves the VPN connected and your saved pairings intact.

## If pairing fails

| Symptom | What to do |
| --- | --- |
| Computer unreachable (`enroll_unreachable`) | Check the network and listener, then retry the same code. |
| Connection failed after the code was sent (`enroll_unanswered`) | The code may already be used. Generate a new code. |
| Code expired or used (`enroll_code_rejected`) | Generate a new code. |
| Device key failed (`enroll_device_key`) | Check the [connection diagnostics](../connection-diagnostics.md). |
| Saving failed after enrollment | Tap **Retry** to save the issued identity without spending another ticket. |
| SSH host key is not one the tailnet lists | Compare the fingerprints as the alert says, then restart Tailscale on the computer and try again, or pair by QR. |
| SSH cannot verify the selected computer | Check the VPN and MagicDNS, or pair by QR. |

`Documents/rune-onboarding-status.json` records setup stages and error
categories. It excludes raw SSH output, passwords, tokens and tickets.
Both that file and discovery state stay out of backups.

## Enrollment and credential storage

Scans, pasted links and `phux-rune://connect` links all require confirmation.
Each import must supply its own credentials. A QUIC-only link stays QUIC-only.
Tailscale SSH takes host keys from the authenticated network map. Ordinary SSH
also requires the full MagicDNS name to resolve through the VPN to the selected
address. A discovered IP alone cannot establish trust.

Enrollment verifies the certificate chain against the pinned CA and the
fresh device public key. The private key stays in the Secure Enclave
(a Keychain `SecKey` in the simulator). Rust never receives it.

| Storage | Contents |
| --- | --- |
| Keychain (`WhenUnlockedThisDeviceOnly`) | Connection token |
| Preferences | Endpoint, public pin, session, public certificate chain and key tag |
| Never saved | Enrollment ticket |

The app saves a replacement before retiring the old token. It removes
unused keys after failure or cancellation. If Keychain is locked, it queues
the public key tag for cleanup on the next activation.

## Dialing and lifecycle

Reconnect uses the saved endpoint and identity. WebSocket connections outside
loopback require `wss://`, a pin, a token and an enrolled identity. Plain
`ws://` is for loopback development only. Keep credentials out of URLs.

When the app pauses, it releases focus and marks visible panes out of view.
See [iOS qualification](./qualification.md) for background and resume checks.
