# Security policy

## Supported versions

| Version | Supported |
| --- | --- |
| Latest stable release (`vX.Y.Z`, GitHub's Latest) | yes |
| Current LTS release (what `channels/lts.json` names) | yes, security fixes for 12 months from promotion |
| `next` builds | best effort; fixes land on `main` first |
| Anything older | no; update with `phux update` |

How the LTS line is promoted and patched is in
[docs/releasing.md](./docs/releasing.md#lts).

## Reporting a vulnerability

Please do not open a public issue. Report it privately, either way:

- **GitHub**: [report a vulnerability](https://github.com/no-phux/phux/security/advisories/new)
  (preferred: it opens a private advisory we can fix in and publish from).
- **Email**: privacy@phall.io with "security" in the subject.

Include the version (`phux --version`), the platform, and steps or a proof of
concept. The same addresses are in
[phux.sh/.well-known/security.txt](https://phux.sh/.well-known/security.txt).

## What happens next

| Step | When |
| --- | --- |
| We acknowledge your report | within 3 business days |
| We confirm or rule out the issue and tell you its severity | within 10 business days |
| We fix it and publish a GitHub security advisory, with a CVE when one applies | as fast as severity calls for |
| Public disclosure | when the fix ships, or 90 days after your report, whichever comes first |

We keep you updated as we go and agree the disclosure date with you; we'll
move it earlier once a fixed release is out, or later only with your
agreement. Severity uses CVSS 4.0.

## Safe harbor

We won't pursue legal action against research done in good faith under this
policy: you test only your own installs or accounts, avoid harming other
people's data and privacy, don't degrade service for others, give us the
time above before disclosing, and stop and tell us if you reach data that
isn't yours. If in doubt, ask first.

## Thanks

There's no paid bounty. We credit reporters by name (or handle) in the
advisory and here, unless you ask us not to.

No reports have been credited yet.

## Scope

In scope:

- the server (`phux server`) and its local, WebSocket, QUIC and iroh
  listeners, network plugin handoff, pairing and enrollment, and the machine policy
  ([docs/machine-policy.md](./docs/machine-policy.md))
- the relay (`phux relay`, `phux_dial::relay`) and hub links
- clients: the `phux` CLI and TUI, `phux-mcp`, Phux Rune (desktop and mobile),
  and the mobile client libraries
- the install script (`https://phux.sh/install`, `scripts/install.sh`) and
  `phux update`, including release signature and channel manifest checks

Out of scope: vulnerabilities in third-party agents or programs you run inside
a pane, issues that need an attacker who already runs code as your user (the
local socket gives that user full access by design), third-party services
(Tailscale, push services, GitHub), and denial of service by volume.
