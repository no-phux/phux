# Security policy

## Supported versions

| Version | Supported |
| --- | --- |
| Latest stable release (`vX.Y.Z`, GitHub's Latest) | yes |
| Current LTS release (named by `channels/lts.json`) | yes, security fixes for 12 months from promotion |
| `next` builds | best effort; fixes land on `main` first |
| Anything older | no; update with `phux update` |

LTS promotion and patching are documented in
[docs/releasing.md](./docs/releasing.md#lts).

## Reporting a vulnerability

Do not open a public issue. Report privately by either route:

- **GitHub**: [report a vulnerability](https://github.com/no-phux/phux/security/advisories/new).
  Preferred: it opens the private advisory we fix and publish from.
- **Email**: privacy@phall.io, with "security" in the subject.

Include the phux version (`phux --version`), the platform, and steps or a
proof of concept. The same contacts are published in
[phux.sh/.well-known/security.txt](https://phux.sh/.well-known/security.txt).

## What happens next

| Step | When |
| --- | --- |
| We acknowledge your report | within 3 business days |
| We confirm or rule it out and state its severity | within 10 business days |
| We fix it and publish a GitHub security advisory, with a CVE when one applies | as fast as severity calls for |
| Public disclosure | when the fix ships, or 90 days after your report, whichever comes first |

We keep you updated and agree the disclosure date with you. We move it
earlier once a fixed release is out, and later only with your agreement.
Severity uses CVSS 4.0.

## Safe harbor

We will not pursue legal action for good-faith research under this policy:
test only your own installs or accounts, avoid harming other people's data
and privacy, do not degrade service for others, give us the time above
before disclosing, and stop and tell us if you reach data that is not yours.
If in doubt, ask first.

## Thanks

There is no paid bounty. We credit reporters by name or handle in the
advisory and in this policy unless you ask us not to.

## Scope

In scope:

- the server (`phux server`), its local, WebSocket, QUIC and iroh listeners,
  network plugin handoff, pairing and enrollment, and machine policy
  ([docs/machine-policy.md](./docs/machine-policy.md))
- the relay (`phux relay`, `phux_dial::relay`) and hub links
- clients: the `phux` CLI and TUI, `phux-mcp`, the desktop and mobile apps,
  and the mobile client libraries
- the install script (`https://phux.sh/install`, `scripts/install.sh`) and
  `phux update`, including release signature and channel manifest checks

Out of scope: vulnerabilities in third-party agents or programs run inside a
pane; issues needing an attacker who already runs code as your user (the
local socket gives that user full access by design); third-party services
(Tailscale, push services, GitHub); and denial of service by volume.
