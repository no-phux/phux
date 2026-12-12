# Scheduled iPhone delivery

[`phone.sh`](./phone.sh) updates an explicitly authorized, already paired
iPhone without TestFlight, one command for every step below:

```sh
just phone                      # the newest main whose ci passed
just phone --rev main           # main as it is now, once fully qualified
just phone install-watch        # LaunchAgents: the page, and a pass every 2 minutes
just phone uninstall-watch      # both; the page goes offline
```

A watcher pass does nothing until main's newest green commit changes what
the app is built from; then it builds that commit, publishes it to the
permanent page and installs it when the phone is reachable and older. A
phone it cannot reach gets the build on a later pass; the page has it
meanwhile. Its logs, page and signed builds live in `~/.local/state/phux-phone`
(`RUNE_PHONE_HOME`); a warm worktree there keeps each build incremental.
To switch clones without moving the page or signed builds, set `RUNE_PHONE_SRC`
to an absolute path for a dedicated, detached worktree of the new clone.
Use it for the first qualified build and `just phone install-watch`; the agent
remembers that path. Never point it at a development checkout.
Rerun `install-watch` after `phone.sh` changes. The upstream follower no
longer delivers the phone.

Both the command and installed watcher select native Apple host tools before
compiling Cargo's xtask. They discard inherited Nix SDK/compiler/linker
overrides, including a stale PATH captured without `IN_NIX_SHELL`. The watcher
installs its shared Apple environment helper alongside the script. Private
outputs stay owner-only; app resources are built with normal deployment modes,
and a readable profile copy is staged before signing without changing the
protected original.

Its private configuration is `~/.config/phux/phone.json`
(`RUNE_PHONE_CONFIG`), **outside Git and outside the public website**:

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

Validate this as data, never shell-source it. Require `schema == 1`;
`enabled == false` disables delivery without signing, publishing or installing.
Require `enabled == true` and complete, well-formed fields before proceeding.
Reject malformed configuration and missing fields; never guess another device,
profile, signing identity, path or host.

`keychain` is optional. When supplied, require an absolute existing file and
pass it as `ios package-ota --keychain`; it scopes CMS decoding and every
signature without changing global keychain defaults, trust or key access.
Check lock state and the configured identity in that exact keychain. A
process-default system keychain being locked does not mean the selected login
keychain is locked.

Use owner-only permissions. `base_url` is the page's private HTTPS URL,
which a Tailscale Serve mapping already sends to loopback `port` (default
18464); `phone.sh` never changes Tailscale Serve. Profiles, signing data,
receipts, app containers and logs are never web content.

## Reconcile before building or signing

Select the newest main revision whose `ci` workflow passed on push; an
explicit `--rev` is the caller's choice instead. Both paths require the
canonical exact-source `ci-green` check, including full native qualification,
before building or installing. A release is not required.
Desktop publication does not install the phone; a debug simulator artifact
is not a device build.

Read the marketing version from that revision's Rune manifest and derive its
numeric build identity below. **Query the phone first**, before a costly
build or any signing/publication:

```sh
xcrun devicectl device info apps --device REGISTERED_PHONE_UDID \
  --bundle-id sh.phux.rune.ios --include-all-apps --timeout 30 \
  --json-output /absolute/private/apps-before.json
```

Compare the app's `version` and `bundleVersion` numerically with the candidate.
Stop if it already matches or is newer; never downgrade. In particular, a
locked signing keychain must not make an already-current phone falsely pending.
Either newer marketing **or** newer build stops the update, even when the
other number is older. Trailing zero components compare numerically equal.
An unavailable query leaves the installed state unknown, even when an earlier
receipt exists. Signing an OTA fallback can still be useful, but does not prove
the phone needs or received it.

## Distinguish development builds

Same-version development updates need distinct `CFBundleVersion` values.
For main's commit count `n` from `git rev-list --count REVISION`, use these
three numeric components:

```python
build = f"{1 + n // 10000}.{(n // 100) % 100}.{n % 100}"
```

This increases along main and fits Apple's numeric build components. Build
that exact clean revision with `cargo xtask ios build --target device --release` in an
isolated worktree; verify `build.json`'s revision, target and release profile.
Stamp the derived build number and a `PhuxRuneSourceRevision` string containing
the full revision into the **unsigned** app's Info.plist, before calling
`cargo xtask ios package-ota`. Keep `CFBundleShortVersionString` unchanged. Record the source
revision and both versions in private evidence. Never modify the source tree
or a previously signed bundle.

## Sign, publish and install

Reuse the [existing packager](./docs/build.md#direct-installation-without-testflight)
and authorized local identity/profile/device. All entitlement, expiration,
signature, platform and device-coverage checks remain mandatory.

Package using a fresh revision-prefixed immutable child URL under `base_url`,
then publish **only `site/`** at the matching child of the page's
`scheduled/` directory; the page keeps the newest three. Verify the HTTPS page/manifest MIME
types and the **complete** downloaded IPA's SHA-256 against the signed local
artifact, not just a header or partial download.

On a retry, reuse an existing immutable artifact only after verifying its
exact source revision, marketing/build versions, signature, current profile
authorization/device coverage and full HTTPS digest again. Never overwrite
an immutable preview or treat its existence as successful delivery.

For a pending update, attempt an in-place install of the **signed** Payload
bundle through this device's existing pairing:

```sh
xcrun devicectl device install app --device REGISTERED_PHONE_UDID \
  '/absolute/scratch/rune-ota/Payload/Phux Rune.app' --timeout 120 \
  --json-output /absolute/private/install.json
xcrun devicectl device info apps --device REGISTERED_PHONE_UDID \
  --bundle-id sh.phux.rune.ios --include-all-apps --timeout 30 \
  --json-output /absolute/private/apps-after.json
```

Require the independent after-query's `version` **and** `bundleVersion` to match
the signed bundle before writing `installed.json`. Record the source revision, both
versions, authorized device, query evidence and signed-artifact digest.
Installation-command success alone is not verification. Never uninstall to
update: app data and Keychain pairing must remain intact. Do not re-pair,
clear credentials, launch the user's app or manufacture a new device connection.

## Blockers are not success

The paired-device install can run unattended only while Apple/device trust,
signing access and connectivity permit it. Do not extract login passwords,
export keys, change Keychain security or remove consent to make it pass.
Report the exact blocker and keep delivery pending in Beads/journal for the
next tick. Preserve a verified private signed OTA fallback when signing
succeeds; opening that link and any Apple prompts still need on-phone approval.
OTA publication is **not a silent remote installation**. Installed-version
evidence is not launch, OS keyboard/IME, accessibility or physical-feel proof.

## One permanent download page

`phone.sh install-watch` also keeps a bookmarkable `/scheduled/` page up as
the LaunchAgent `sh.phux.rune-phone-site`: `cargo xtask ios serve-ota` over
`~/.local/state/phux-phone/site`, whose `scheduled/` child holds the
published build directories, with the HTTPS URL mapped to that root. By hand:

```sh
cargo xtask ios serve-ota \
  --directory ~/.local/state/phux-phone/site \
  --base-url https://private.example/rune-preview/ \
  --port 18464
```

It serves the site directory only, never a packaging directory, signing
profile, delivery receipt or app container. A published build directory is
never rewritten; it is removed once three newer ones exist.

The page reads published children on each request and disables HTML caching.
It selects the highest numeric marketing version, then numeric build number,
from matching Rune device IPA/manifest metadata. Missing or incomplete copies
(including truncated XML manifests or embedded app metadata), wrong bundles/platforms,
mismatched versions, external asset URLs and symlinked candidates do not replace
the last usable build. This is discovery of already
published artifacts, not a replacement for the signing, qualification and
complete HTTPS digest checks above. Publish only approved immutable sites.

On the phone, turn on Tailscale, open the permanent page in Safari and use
**Share → Add to Home Screen**. The same page shows future published builds
without restarting the host or changing the bookmark. **Install on iPhone**
opens Apple's explicit installation flow; a download page is not installation
evidence and never silently updates the phone.
