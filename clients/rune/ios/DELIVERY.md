# Scheduled iPhone delivery

[`phone.sh`](./phone.sh) updates an explicitly authorized, already paired iPhone
without TestFlight:

```sh
just phone                      # the newest main whose ci passed
just phone local                # test main here, sign and publish without Actions
just phone --rev main           # main as it is now, once fully qualified
just phone install-watch        # LaunchAgents: the page, and a pass every 2 minutes
just phone uninstall-watch      # both; the page goes offline
```

A watcher pass idles until a green commit changes what the app is built from, then
builds it, publishes it to the permanent page and installs it on a phone it can
reach that is older. An unreachable phone gets the build on a later pass, and the
page keeps it meanwhile.

State is `~/.local/state/phux-phone` (`RUNE_PHONE_HOME`), with a warm worktree that
keeps builds incremental and native Apple host tools rather than inherited Nix
overrides. Set `RUNE_PHONE_SRC` to an absolute detached worktree to use another
clone, never a development checkout, and rerun `install-watch` after `phone.sh`
changes.

## Configuration

Private configuration is `~/.config/phux/phone.json` (`RUNE_PHONE_CONFIG`),
**outside Git and outside the public website**:

```json
{
  "schema": 1,
  "enabled": true,
  "device_udid": "REGISTERED_PHONE_UDID",
  "profile": "/absolute/private/Rune.mobileprovision",
  "identity": "APPLE_DISTRIBUTION_CERTIFICATE_SHA1",
  "keychain": "/absolute/private/login.keychain-db",
  "base_url": "https://private.example/rune-preview/scheduled/",
  "port": 18464
}
```

Read it as data and never shell-source it: require `schema == 1`, and
`enabled == true` needs every field complete and well formed; `enabled == false`
disables delivery entirely. Reject malformed or missing values rather than guessing
a device, profile, identity, path or host. An optional absolute `keychain` scopes
CMS decoding and every signature through `ios package-ota --keychain` without
changing global defaults, trust or key access. Use owner-only permissions. `base_url`
is the page's private HTTPS URL, already forwarded by an existing Tailscale Serve
mapping to loopback `port` (default 18464) that `phone.sh` never changes; profiles,
signing data, receipts, app containers and logs are never web content.

## Let this Mac qualify private builds

For a one-off run use `just phone local`. For continuous delivery set
`"local_qualification": true` in the private configuration and run
`just phone install-watch`. Leave it out for the hosted CI policy.
The local watcher fetches `origin/main` and reuses the signed build when
app sources have not changed. It needs Git access, Xcode, an iOS simulator
and the toolchain in [Build and qualify](./docs/build.md).

The Mac runs Rune phone tests, builds a simulator app and server from the
same detached revision, and qualifies input and lifecycle over both QUIC
and WSS before building for the phone. See `qualification/run.log` in the
private state directory. Only a successful run records `qualification/passed`
for that full SHA. Failed tests leave the previous page available. This mode
applies only to private device delivery; store releases keep their own gates.

## Reconcile before building or signing

In hosted mode take the newest main revision whose `ci` workflow passed on push, or an explicit
`--rev`; both need the canonical exact-source `ci-green` check, native qualification
included, before anything is built or installed. Desktop publication does not install
the phone, and a debug simulator artifact is not a device build.

Read the marketing version from that revision's Rune manifest, derive the build
number below, and **query the phone first**, before any costly build, signing or
publication:

```sh
xcrun devicectl device info apps --device REGISTERED_PHONE_UDID \
  --bundle-id sh.phux.rune.ios --include-all-apps --timeout 30 \
  --json-output /absolute/private/apps-before.json
```

Compare `version` and `bundleVersion` numerically with the candidate and stop if
either matches or is newer: never downgrade, and never let a keychain problem make
a current phone look pending. An unavailable query leaves installed state unknown,
receipt or not, and an OTA fallback can still help but proves neither need nor
receipt.

## Distinguish development builds

Same-version development updates need distinct `CFBundleVersion` values, which
`phone.sh` derives from main's commit count `n` (`git rev-list --count REVISION`) as
three numeric components that rise along main:

```python
build = f"{1 + n // 10000}.{(n // 100) % 100}.{n % 100}"
```

Build that exact clean revision with
`cargo xtask ios build --target device --release` in an isolated worktree, check
`build.json`'s revision, target and release profile, then stamp the number and a
full-revision `PhuxRuneSourceRevision` into the **unsigned** app's Info.plist before
`cargo xtask ios package-ota`, leaving `CFBundleShortVersionString` alone. Never
modify the source tree or a signed bundle.

## Sign, publish and install

Reuse the [existing packager](./docs/build.md#direct-installation-without-testflight)
with an authorized identity, profile and device; every entitlement, expiration,
signature, platform and device-coverage check stays mandatory.

1. **Package** under a fresh, revision-prefixed immutable child URL of `base_url`.
2. **Publish only `site/`** at the matching child of the page's `scheduled/`
   directory, which keeps the newest three.
3. **Verify** the HTTPS page and manifest MIME types and the **complete**
   downloaded IPA's SHA-256 against the signed local artifact, not a header or
   partial download.
4. **On a retry**, reuse an immutable artifact only after re-verifying source
   revision, versions, signature, profile authorization, device coverage and full
   HTTPS digest; its existence is not delivery.

For a pending update, install the **signed** Payload bundle in place through the
device's existing pairing, then repeat the query above into `apps-after.json`:

```sh
xcrun devicectl device install app --device REGISTERED_PHONE_UDID \
  '/absolute/scratch/rune-ota/Payload/Phux Rune.app' --timeout 120 \
  --json-output /absolute/private/install.json
```

Require the independent after-query's `version` **and** `bundleVersion` to match
before writing `installed.json`, recording revision, both versions, device, query
evidence and artifact digest: command success alone verifies nothing. Never
uninstall to update, so app data and Keychain pairing survive, and never re-pair,
clear credentials, launch the app or manufacture a connection.

## Blockers are not success

Unattended install needs Apple and device trust, signing access and connectivity.
Never extract login passwords, export keys, weaken Keychain security or remove
consent to make it pass; report the exact blocker and leave delivery pending in
Beads or the journal for the next tick. Keep a verified private OTA fallback when
signing succeeds, but opening it and answering Apple's prompts still needs on-phone
approval: publication is **not** silent remote installation, and installed-version
evidence proves nothing about launch, OS keyboard or IME behavior, accessibility
or physical feel.

## One permanent download page

`phone.sh install-watch` also keeps a bookmarkable `/scheduled/` page up as the
LaunchAgent `sh.phux.rune-phone-site`: `cargo xtask ios serve-ota` over
`~/.local/state/phux-phone/site`, whose `scheduled/` child holds the published
builds and is mapped to the HTTPS URL.

```sh
cargo xtask ios serve-ota \
  --directory ~/.local/state/phux-phone/site \
  --base-url https://private.example/rune-preview/ \
  --port 18464
```

It serves that directory and nothing else, never rewrites a published build, and
removes one once three newer ones exist. Each request re-reads the children with
HTML caching off and offers the two newest distinct builds by numeric marketing
version, then build number, among matching Rune device IPA and manifest metadata, skipping anything
incomplete, mismatched, off-platform, external or symlinked. Discovery is not
verification, so publish only approved immutable sites.

On the phone, turn on Tailscale, open the page in Safari and choose
**Share → Add to Home Screen**; later builds appear without restarting the host or
changing the bookmark. **Install on iPhone** opens Apple's explicit flow, because
a page is not installation evidence and never updates the phone silently.
