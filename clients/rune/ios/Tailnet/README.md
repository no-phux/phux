# RuneTailnet

Independent native tailnet directory and authenticated SSH pairing for the phux
iOS app. The app imports `RuneTailnet`; no PhuxKit or SwiftUI dependency.

## App contract

```swift
let directory = EmbeddedTailnet(hostName: "phux-rune-ios")
for await snapshot in directory.snapshots() { /* display state and peers */ }
await directory.signOut()

let systemVPNIsOn = TailnetPairing.hasSystemTunnel()
let link = try await TailnetPairing.bootstrap(
    peer: selectedPeer, username: username, password: optionalExplicitPassword,
    onBanner: { checkURL in /* display a user-initiated sign-in button */ }
)
// Pass link directly to the shared Rust pairing parser. Never log it.
```

`TailnetPeer`, `TailnetSnapshot`, their phases and `TailnetDirectory` follow the
phux-mobile reference APIs without its email-derived SSH username guess, because a
tailnet owner is not an operating-system account.

### Directory lifecycle

- Cancel the stream's consuming task to stop the directory node.
- State lives in Application Support, excluded from backup; the SDK disables log
  uploads before creating a node.
- Sign-out resets authentication, closes the node, deletes its state and ends
  active streams; start a new stream to resume discovery.
- No key export is exposed.

### SSH authentication and failures

- `none` is always tried first.
- `SSHFailure.authenticationFailed(passwordAccepted: true)` lets the app ask for
  the computer account password; `false` means the server wants a step this client
  cannot answer, such as keyboard-interactive one-time codes or a second factor.
  `.keyOnly` means the server offered `publickey` and no `password`, so the app
  points at `phux pair` rather than asking for a password.
- `onBanner` receives only a bounded `https://login.tailscale.com/a/...` check URL
  for netmap-pinned Tailscale SSH, never arbitrary SSH output.
- `.hostKeyMismatch` carries the refused key and the listed ones as public
  fingerprints (`HostKeyMismatch`). Nothing dials again until the person taps
  **Try Again**, which compares with the keys the netmap lists by then.
- Other failures implement `LocalizedError` and carry no remote output or pairing
  secrets.

`through: TailnetJumpHost` reaches the computer through one jump host, as `ssh -J`
does: it signs in, opens a direct-tcpip channel to the computer's netmap IP and runs
the second session over it. The jump host is a peer from the same netmap
(`TailnetJumpHost.parse` takes `account@machine`), host-key-pinned exactly like a
chosen computer; its failures are `TailnetPairingError.jumpHost` and
`.unreachableThroughJumpHost`.

### Network and pairing rules

- The embedded node is a directory, not a system VPN. Pairing requires a system
  `utun` interface carrying `100.64.0.0/10` or `fd7a:115c:a1e0::/48`, and ordinary
  SSH also needs the selected MagicDNS name to resolve to the same netmap IPs.
  Tailscale SSH pins its host keys from the netmap, and both modes dial the checked
  IP without a second lookup.
- Pairing only locates an existing `phux` and runs `pair --json --enroll --name`
  under `umask 077`. It never installs, upgrades, starts or adopts a server, so
  failures need the operator to configure a running paired server with reachable
  QUIC.
- Script output is bounded and only the JSON after the last marker is consumed;
  neither stdout nor stderr reaches the user or the log.
- Returned destinations must match the selected peer's netmap IPs or exact
  MagicDNS name, and wildcard listeners are rewritten to the authenticated peer IP.
  The final link is canonical HTTPS at `phux.sh/connect`, QUIC-only, and Rust owns
  all token, certificate, CA and enrollment validation before persistence.

## Direct build integration

`xtask/src/ios/build/tailnet.rs` exports:

```rust
prepare(host: &mut impl Host, out: &Path, env: &Env, sim: bool, release: bool) -> Result<Payload>
```

`sim` selects simulator or device. Its payload feeds the app build: append
`swift_flags` to the `swiftc` command, copy `frameworks` into the app's `Frameworks`
directory and sign each before the app, copy `resources` to the app root preserving
bundle names, and append `notices` to app notices.

Source mirrors, caches, artifacts and build products live under `out/tailnet`, and
the helper never touches signing keys or the system VPN. SwiftPM uses the
checked-in exact dependency lock and cannot update it; the TailscaleKit archive's
SHA-256 is verified before extraction, cached archives included, so SwiftPM links
that verified local binary instead of downloading another copy.
`RUNE_TAILSCALE_ARCHIVE` supplies an offline archive with the same mandatory
checksum.

The package builds with SwiftPM's `swiftbuild` engine, an explicit iOS SDK
(`arm64-apple-ios26.0[-simulator]`) and warnings as errors for `RuneTailnet` and
`RuneTailnetTests` in every configuration, scoped to first-party targets because
forwarding that globally conflicts with SwiftBuild's warning suppression on Xcode
26; the direct UIKit compiler keeps its own gate. Build commands, logs and
`integration.json` are retained under `out/tailnet`, and no worktree `.build` is
created.

## Tests and attribution

`cargo test -p xtask ios::build` (in `clients/rune`) tests the helper without a
network or Apple credentials. Swift package tests cover directory JSON, tunnel and
netmap guards, bounded script parsing, safe POSIX quoting and destination binding,
plus real local SSH exchanges: authentication, pins, exec input/output/status,
refusal, output limits, deadlines, cancellation and a jump-host session. Run them
with a source mirror and explicit scratch and cache paths as the helper does, with a
macOS SDK and triple for host tests; no sign-in is needed.

Directory, status, SSH and system-tunnel primitives are adapted with the owner's
authorization from phux-mobile's PhuxTailnet and OpenCodeTailnet (Copyright 2026
Phil Hall). `license-sources.json` pins the 30 Go/Tailscale modules and each
artifact license text's SHA-256; the helper fetches the exact public upstream
texts, verifies every hash and caches them under `out/tailnet/licenses`.
`cargo xtask ios license-sources` regenerates that file from the pinned
`scripts/licenses/tailscalekit.json` inventory, whose commit and hash are recorded
in `xtask/src/ios/build/license_sources.rs`; other Swift package license texts come
from the resolved dependency checkouts during the build.
