---
group: connect
order: 1
nav: Connect over SSH
---

# SSH

For one visit, run `phux attach --ssh me@box`.

For regular access, [add the host](./remote.md#adding-a-machine) over SSH
and attach directly. Both routes use your SSH config, jump hosts and keys.
Enable [agent forwarding](#ssh-agent) only on trusted hosts.

## Signing in once

Sign in at the terminal or in the desktop dialog (`SSH_ASKPASS` on Linux).
phux reuses the connection for five minutes after its last use. It keeps
the control socket in the private directory `/tmp/phux-ssh-<uid>` and
leaves your `ControlMaster` and `LocalForward` settings alone.

- **No prompt:** scripts and `BatchMode yes` require a noninteractive login.
- **Repeated prompts:** SSH may need another connection beyond `MaxSessions`.
- **Sign-in failed:** phux retries `MaxStartups` rejections. Cancelling or
  failing authentication stops retries. Choose **Retry** in the app or
  rerun the command. For details, use the `ssh -v` command phux prints.

## When the host key changes

**Verify the new fingerprint with the host's operator first.** A changed key
can mean a reinstall or an intercepted connection. After verification, use
the `ssh-keygen -R` command phux prints to remove the old key.

## Keys in an agent

`ssh` finds your agent via `IdentityAgent` in `~/.ssh/config`, else inherited `SSH_AUTH_SOCK`. An app opened from the Dock has no `SSH_AUTH_SOCK`, so an agent-only key (1Password, Secretive) fails with `Permission denied (publickey)`. Either fixes it; `IdentityAgent` wins:

```
# ~/.ssh/config
Host *
    IdentityAgent ~/.1password/agent.sock
```

```toml
# config.toml
[rune]
ssh-agent = "~/.1password/agent.sock"
```

## Keys in hardware

Two keys reach a machine: your ssh key (use `sk-` or a hardware agent to keep it in hardware), and the key behind the certificate `phux host add` enrolls. On a Secure Enclave Mac, `--hardware-key` keeps that certificate key in the enclave:

```sh
phux host add me@mini --hardware-key
phux host add mini --code LINK --hardware-key
phux host renew mini --hardware-key            # migrate file key
```

The key never leaves the chip; the file only references this Mac's enclave, so a copy signs nothing elsewhere. It doesn't stop same-user programs here from asking the enclave to sign without a prompt. Renewal keeps the old key until the new certificate is here and checked. `phux host ls` shows `hardware` or `file`; machines without an enclave refuse the flag unchanged.

## Environment variables from your login

**A pane lacks an SSH login variable.** Set it under `[defaults.env]`, run `phux upgrade`, and open a new pane; existing shells keep their environment. Precedence: `--env`, `[defaults.env]`, server environment, platform default.

## Attaching over SSH

```sh
phux attach --ssh me@box
```

```text
ssh login ──▶ remote server opens a one-shot QUIC listener (in memory)
                    │
                    ├─ QUIC works ──▶ attach runs over QUIC (roams)
                    └─ refused or UDP blocked ──▶ stream through ssh (logs in again on drop)
```

SSH logs in, starts the remote server if needed, and opens a QUIC listener for this attach alone; SSH exits and the session runs over QUIC, surviving network changes. Listener and token live only in memory and vanish shortly after detach. `--udp-ports 60000-61000` keeps the listener in one firewall rule.

The server opens that listener only in `paired` mode and admits only an enrolled client certificate. If refused or UDP is blocked, phux explains and carries the session through `ssh`, which doesn't roam: on a drop it logs in and re-attaches. phux remembers a UDP-unanswered host for a day (`udp-unanswered` in the state directory) and keeps probing. An SSH login failure or missing phux is an error, not a fallback.

## Forwarding a port

```sh
phux forward -L 3000:localhost:3000 --remote mini
```

Like `ssh -L` over phux: listens on `127.0.0.1:3000` here and carries connections to `localhost:3000` on `mini` until Ctrl-C; `-L 3000` is equivalent. Repeat `-L` for more ports; if one can't listen, none does. On a drop, open connections close but listeners stay and resume after reconnect; a cut-off transfer ends early, not with an error. No `-D`/UDP; on phux 1.x forwards don't reach a [linked machine](./remote-reference.md#linking-machines).

```sh
phux forward @3 --remote mini        # pane @3's ports
phux forward @3:5173 --remote mini   # only 5173
```

`@3` forwards ports the pane [listens on](./building.md#which-ports-a-pane-listens-on)
on loopback or all interfaces. Check the printed local ports: phux picks
another if one is busy. Run the command again for ports opened later.

```sh
phux forward -R 8080:localhost:3000 --remote mini
```

```text
-L   your computer:3000  →  mini:3000
-R   mini:8080           →  your computer:3000
```

`-R` listens on `127.0.0.1` by default. Prefix the port with `localhost:`
for both loopback families or `[::1]:` for IPv6 only. Use port `0` to let
the server choose. Check the printed address and port.

A disconnect closes active connections. On reconnect, phux tries the same
remote port again. If it's taken, phux warns and drops only that listener.
Combine `-L`, `@N` and `-R` in one command. Ctrl-C stops them all.

```sh
phux forward ls --remote mini     # all listeners, all clients
phux forward close 3 --remote mini
```

`ls` shows listener IDs, endpoints and clients. Use `--json` in scripts.
`close` can stop another client's listener. Existing server connections
finish, and the listener stays closed after reconnect. Listing requires
`inventory@global`; opening or closing requires `input@global`.

By default, the server connects only to loopback. In the server's
[configuration](./reference/config.md), use `[forward]` to disable forwarding
or add exact `host:port` targets to `allow`. The server connects as its own
user. Only list targets every `input@global` holder may reach.

```sh
phux forward -L 8080:/run/user/1000/app.sock --remote mini   # remote socket
phux forward -R 8080:/tmp/dev.sock --remote mini             # local socket
```

Both ends need `FORWARD_UNIX` for Unix socket targets. Listeners use TCP.

- `-L`: add the exact absolute path to `allow`. **Use a trusted directory.**
  The check compares path strings, but the connection follows symlinks.
  Someone who can replace the socket could redirect it.
- `-R`: your client connects only to the local path you specify.

## ssh-agent

```toml
# config.toml here
[[remote]]
name = "mini"
endpoint = "quic://mini:8788"
forward-agent = true
# forward-agent-keys = ["SHA256:Xr0..."]   # only these (ssh-add -l format)
```

Like `ssh -A` while attached: during `phux attach mini` or while the app shows `mini`, `ssh`/`git` in panes use this machine's agent keys (`SSH_AUTH_SOCK`; app: `[rune] ssh-agent` first) from whichever machine attached last. On detach the previous machine answers; reconnect offers again. If `mini` doesn't forward agents or none exists here, attach says so once and continues. `forward-agent-keys` limits listed/signed keys.

Each signature first asks (pane, host, key); anything but a deliberate yes refuses: TUI Left then Enter or Sign; app ⌘Return (Ctrl+Shift+Return on Linux) or its button. A question ignores both for half a second; typing never answers. Unanswered, it refuses after 60 s. No "always allow"; listing keys isn't asked about.

In the Blood app, choose Computers, the computer, then **Lend Your SSH Keys**. It is kept under `[lend-keys]` in `desktop.toml` beside `config.toml` and goes before `forward-agent` there.
Each signature shows a card that says which pane asks; only a click on **Sign Once** signs, never a key.

On the server, set `agent = true` under `[forward]` and run `phux upgrade`. New panes get `SSH_AUTH_SOCK` pointing at the server's owner-only broker socket, **replacing** any inherited agent even when no client serves. Existing panes keep their old value; the path survives restarts. Both ends allow only listing and signing; the client refuses signatures for keys its agent lacks.

An unanswered request fails at once with no serving client, or after 60 s; its pane gets a [note](./scripting.md#notes) why, at most every five minutes. Only clients watching that pane see it.

**While a client serves, any process in any pane on that server, run by anyone reaching the server's user account, can ask your agent to sign.** The pane is the server's guess from the process's session and parents: any process of that user can impersonate another pane's, and one that left its pane (`tmux` server, daemon) shows `pane unknown` and leaves no note. The question doesn't say what is signed, so say yes only when expecting a request. Offering needs `input@global`.

Without an attached client, or to sign without asking:

```sh
phux forward --agent --remote mini
```

It serves until Ctrl-C and asks on its terminal; anything but `y` refuses. Without a terminal every signature is refused; `--yes` signs without asking, exactly `ssh -A`. Obeys `forward-agent-keys`.

```text
phux: let pane @3 on mini sign with SHA256:Xr0... (me@laptop)? [y/N]
```

The [audit log](./security.md#audit-log) records each forwarded connection, listener start/end, and signature request, never data. Wire contract (timeouts, flow control, limits, errors): [`phux-protocol/src/forward.rs`](../crates/phux-protocol/src/forward.rs); tags: [kinds](./reference/kinds.md).

## Opening links

A screenless machine's program can ask to open a link on yours:

```sh
phux open-url https://phux.sh
```

On headless servers outside macOS, phux sets `BROWSER` when no browser or
display is configured. It also adds a fallback `xdg-open` at the end of
`PATH`. Set `browser-shim` under `[defaults]` to enable this on a remote
Mac or disable it elsewhere. If the browser can't open, the fallback
prints the URL and copies it to the clipboard.

The client that last typed in the pane asks before opening a link.
Check the machine, pane and full URL. Press **O** after one second to
open it. Enter, Esc or no answer declines. The URL must use HTTP or HTTPS
and include a host without a username. Phones, nested terminals, terminal clients
over SSH and clients without a desktop don't prompt.

### Localhost on a remote machine

`localhost` refers to the machine running the pane. The app forwards the
port before opening the page, including for a sign-in callback. Stop a
forward in the palette. Leaving the machine in that app window stops them all.

| Symptom | What to check |
| --- | --- |
| The browser opens a different port | The local port was busy. The app picked a free one. |
| Sign-in won't open | The callback needs its exact port. Check what's listening locally. |
| A page loads but its API hangs | The API may use a second port. Choose **Forward** for that port in the palette. It must be free locally. |
| A port isn't offered | Check that the pane listens on loopback or all interfaces, below port 32768. Linked machines don't offer ports. |

On a phone, forwarding runs inside the app. If the operating system suspends
phux while you browse, return to phux to resume the connection.

A forward listens on loopback, so any local program can connect and reach that port on the server's machine as you, as with `ssh -L`; on a phone that includes every other app, past the sandbox. Stop unneeded forwards.

Forwarding requires `[forward] tcp` and `input@global`. The first connection
can still fail if nothing is listening remotely. A [linked machine](./remote-reference.md#linking-machines)
cannot forward its pane's `localhost` links. The `--remote` terminal UI
needs the same port free locally and keeps the forward until exit.

A [machine policy](./machine-policy.md) turning forwarding off wins either side: the server serves no forwards, and your app and terminal UI forward no port for a link and say why.

Asking needs `input` on the pane. The [audit log](./security.md#audit-log) records the request and answer with only the link's host. Wire contract: [`phux-protocol/src/open_url.rs`](../crates/phux-protocol/src/open_url.rs).
