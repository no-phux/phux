---
group: connect
order: 3.5
---

# Machine policy

What an administrator of a machine turns off for every one of its users.
It overrides every user config, flag and environment variable. The threat
model around it is in [Security](./security.md).

An administrator can turn features off for every user of a machine in
`/etc/phux/policy.toml`. Root must own the file and its directory, no one
else may write either, and no user config or flag overrides it.

```toml
allow-remote = false      # no network listener, iroh, relay or hub uplink
allow-pairing = false     # `phux pair` mints nothing
allow-relay = false       # no relay tunnel
allow-forwarding = false  # no `phux forward`
managed-by = "Example IT" # named in every refusal
min-version = "1.0.0"     # an older phux locks everything
```

Each `allow-*` key defaults to `true`, and `allow-remote = false` locks
pairing and relays too. A starting server leaves each locked entry point
closed and logs it; with remote access locked it runs as
`[policy] mode = "local"`. `phux pair`, `phux relay`, `phux forward` and
`phux service install --quic` refuse, naming who manages the machine. The
server reads the policy when it starts, so `phux upgrade` applies a change
without closing panes.

On macOS an MDM tool (Jamf, Kandji, Intune and the like) can set the same
keys with a configuration profile for the `sh.phux.policy` domain instead
of dropping the file. Install it at device (computer) level: phux reads
only `/Library/Managed Preferences/sh.phux.policy.plist`, which macOS keeps
root-owned, and never a user's own preferences. When both the file and a
profile exist, a feature either one turns off stays off. In Jamf, add
**Application & Custom Settings**, upload a plist with the keys above and
the preference domain `sh.phux.policy`; or start from the sample profile
[phux-policy.mobileconfig](./assets/phux-policy.mobileconfig) with your own
`PayloadUUID`s (`uuidgen`). `Payload*` keys are ignored;
every other key means the same as in the file.

`phux policy` lists each feature as allowed or locked and the key that
locked it, noting when the profile locked it; `--json` is for scripts (each
feature's `source` is `file` or `profile`, and `profile` describes the
profile). A file or profile root doesn't own, that others can write, or
that doesn't parse locks everything, and `phux policy` then
exits 1 and prints the `chown` or `chmod` that fixes it. A key this phux
doesn't know only warns, so a policy written for a newer phux still
applies.

`phux status` and `phux doctor` also name who manages the machine and what
its policy turns off (`machine_policy` in `phux status --json`), and
`phux doctor` never offers a fix the policy refuses.

## Web pages

`websocket-origins` names the only browser origins a phux WebSocket
listener admits:

```toml
websocket-origins = []                     # no web page may connect
# websocket-origins = ["https://phux.sh"]  # only this one
```

When it's set, loopback pages and `PHUX_WS_ALLOWED_ORIGINS` no longer
count, and token-gated listeners check it too. A refused page gets HTTP
403. Native clients send no `Origin` header and still connect. If both the
file and a profile set it, only origins on both lists are allowed. A policy
that can't be trusted, or that needs a newer phux, admits no web page.
Without the key, the anonymous loopback listener admits loopback pages plus
whatever `PHUX_WS_ALLOWED_ORIGINS` names, and token-gated listeners leave
browsers to the token. WebTransport is reached only by browsers; turn it off
with `allow-remote = false`.
