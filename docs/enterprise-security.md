---
group: connect
order: 3.7
---

# Deploying phux on managed devices

Start with one test device. Verify which connections it allows and how to revoke access before rolling out the policy.

## Trust boundaries

Protect terminal input and output, credentials, forwarded services, shared
files and the integrity of approvals. Treat peers, networks, web pages and
programs printing terminal output as untrusted. A local process running as
the owner can control the server through its Unix socket. Machine policy
governs this binary; use OS controls for arbitrary programs running as that
user, replacement binaries and an administrator who can change the policy.

```text
machine policy (root-owned /etc/phux/policy.toml or MDM profile)
        │ limits what this binary may open
        ▼
phux server + CLI ── outbound listeners, relays, hubs, iroh, overlay
        │
        ├─ approved executable + OS/EDR egress rules ── network plugin ── proxy
        └─ local Unix socket (same OS user = full control by design)
```

By default the server listens only on the local socket. With
`[policy] mode = "paired"`, which `phux host add` sets, the default profile
can also [open private network listeners](./remote-reference.md#who-can-connect) on
TCP 8787 and UDP 8788. Set `PHUX_NO_AUTO_LISTEN` in the server's environment
to disable automatic binding. Other listeners, outbound relay tunnels, hub
links and iroh discovery require configuration. Inventory
[remote access](./remote.md), SSH,
[update checks and notifications](./privacy.md), agent integrations and
commands launched in panes separately. A session transport rule cannot
firewall software running inside a terminal.

On a paired connection, phux checks credentials even on an approved network.
Use a distinct [workload certificate](./security.md) and narrow scopes for
automation. A paired person's credential can grant full control. Restrict
forwarding separately: a reachable service may otherwise become reachable
through the server.

## Deployment controls

1. Install the approved `phux` executable (and on macOS, optionally
   `phux Server.app`). Inventory the absolute path with `command -v phux`.
   Control alternate copies with your application allowlist.
2. For local-only use, set `allow-remote = false` and
   `allow-forwarding = false` in `/etc/phux/policy.toml`. Set `managed-by` to
   the help desk name. Root must own both directory and file, and only root
   may write either. On macOS, deploy the
   [sample profile](./assets/phux-policy.mobileconfig) at device scope: use
   Jamf Pro computer configuration profiles, Kandji's Custom Profile library
   item or Intune's macOS Custom configuration profile. Replace identifiers
   and UUIDs, and set both switches in the `sh.phux.policy` payload. Check
   `phux policy --json` on a pilot device before rollout.
3. For corporate TCP paths, configure [network plugins](./network-plugins.md).
   Allow only the approved executable in EDR and limit its egress to the
   proxy and required DNS servers. Deny direct egress from phux at the OS
   boundary. Verify a blocked provider fails without a direct retry. Apply
   policy before starting the server; restart under change control and test
   a new connection. A cold restart ends live terminals.

The core CLI and server probe a separately installed `tailscale` command for
overlay addresses and MagicDNS. Cover alternate paths including
`PHUX_TAILSCALE` and `/Applications/Tailscale.app` in application controls.
Blocking a CLI does not disable existing OS routes; filter those separately.
The [iOS app build](../clients/rune/ios/docs/build.md) embeds TailscaleKit.
Desktop process rules cannot disable that framework; manage the app and
device network access separately.

## Investigate and revoke

Use `phux approvals --json` to inspect pending proposals. Check the actor,
method and subjects against [audit records](./security.md#audit-log).
Correlate `approval.held` and `approval.decided` by `detail.id`. For an
approved command that returns local success, look for `command` with the
same ID and `detail.phase = "executed"` under the requester. A failed
permission recheck records `command.refused` with phase `recheck`. Forwarded
actions and asynchronous effects need separate evidence.

Server `LISTEN` records distinguish managed WebSocket bind results
(`detail.route = "plugin"`) from listener policy refusals (`machine_policy`).
Ingress address denials use `connection.refused` with reason `machine_policy`.
Client dial decisions and checks before audit startup are outside this log.

The server rotates signed, hash-chained records under `audit/` in its
[state directory](./reference/files.md#state). Archive `audit-key.pub`
independently. Run `phux audit verify` and ship `phux audit tail --json`
records to restricted storage, resuming with `--since-seq` and monitoring
`audit.write_failures` in `phux perf`. Check for gaps: logging can fail.
Collect provider and EDR events separately.

Revoke a device with `phux pair revoke ID`, a workload with
`phux workload revoke sha256:ID`, or a file grant with
`phux share revoke sha256:ID`. Inspect existing sessions and tunnels,
isolate the host if needed, and confirm a fresh attempt fails. Revocation
cannot recall data already copied or undo a command.

## Verify a release

Download the archive, its `.sha256` and `.sha256.minisig` from the same
[release](https://github.com/no-phux/phux/releases). Obtain a trusted public
key independently from `RELEASE_KEYS` in a reviewed copy of
`scripts/install.sh`. In an empty staging directory, for example:

```sh
set -eu
tag=vX.Y.Z
asset=phux-$tag-aarch64-apple-darwin.tar.gz
minisign -V -H -P "$PUBLIC_KEY" -m "$asset.sha256" -x "$asset.sha256.minisig"
shasum -a 256 -c "$asset.sha256"
```

Require the expected filename and a successful match before extracting.
The same release publishes CycloneDX inventories `phux-$tag.cdx.json`
and `phux-mcp-$tag.cdx.json`. Inspect each with
`jq -r '.components[] | [.name,.version,.purl] | @tsv' FILE`.
The inventory describes dependencies; checksum verification authenticates
the artifact. Neither establishes independent review of the build
environment.

Report suspected vulnerabilities privately under the
[disclosure policy](../SECURITY.md). Include the affected version, platform,
redacted policy, expected decision and observed behavior.
