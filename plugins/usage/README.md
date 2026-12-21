# usage

Publishes this host's AI plan limits as the `phux.usage/v1` Global metadata
key, so every client (the phone, the desktop, a script) can show Claude Code,
Codex, and Grok Build utilization and reset times without its own
credentials.

- `publish-on-attach` and `publish-on-agent-state` run
  `phux agent usage --publish` on the server's `client-attached` and
  `agent-state-changed` hooks. A hook run that finds another publish in
  progress, or runs within ten seconds of the last, exits at once. Vendor
  requests are spaced two minutes apart and back off on rate limits; the key
  is rewritten when a plan's numbers or status change, the host changes, it is
  missing, or every five minutes.
- `show` prints the current readings without publishing.

`phux agent usage --publish --refresh` bypasses the two-minute spacing and
asks every vendor now (a rate-limit backoff still applies).

## What it reads, sends, and shows

It reads Claude Code's Keychain item or `~/.claude/.credentials.json`,
`~/.codex` (session ledgers and `auth.json`), and `~/.grok/auth.json`. Each
token goes only to the vendor that issued it, over HTTPS; none is written,
refreshed, or published. The published key holds plan names, percentages,
reset times, and a 12-hex account fingerprint, never an email or token.
Every client allowed `observe@global` on this server can read it: the owner
socket and every paired device. The full table is in
[plan usage](../../docs/agents.md#plan-usage).

## Turning it on and off

It is opt-in only: no default config or distro enables it. Turn it on with
`phux plugin enable usage` and off with `phux plugin disable usage`
([built-in plugins](../../docs/builtin-plugins.md)). If you added its
manifest to your own `config.toml` instead, `phux plugin disable
com.phux.usage` turns that entry off. Plugin hooks reload on
`phux config reload`; manual config edits need that or a server restart.

Set `PHUX_BIN` to run a phux other than the one on `PATH`.
