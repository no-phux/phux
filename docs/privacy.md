---
group: connect
order: 3.2
slug: network-privacy
---

# Privacy and network connections

See which connections phux opens, what it sends and how to turn each one off.

phux has no telemetry, analytics, crash reporting or account. Programs in
panes, including coding agents, manage their own connections.

```text
By default:     update checks → GitHub releases · sidebar hosts you added
                apt/dnf repository (only if the installer added it)
Opt-in:         usage plugin → agent vendor APIs · organize → TypeSafe Jev
                iroh → n0 relays · phone push → gateway → Apple
                relays/hubs/SSH · plugin and theme Git installs · Tailscale CLI
Never on its own: phux.sh
```

## On by default

| What | Connects to | When | Sends | Turn it off |
| --- | --- | --- | --- | --- |
| Update check in the terminal UI | The same files on `github.com` as the next row | While you are attached: 10 seconds after the session shows, and at most once every 6 hours for all terminals together | A plain `GET` with curl's or wget's own User-Agent; the path names your channel | `[update] check = false`, `PHUX_NO_UPDATE_CHECK=1` in the environment that runs `phux`, or [machine policy](./machine-policy.md) `allow-update-check = false` for every user |
| Update check in the Blood desktop app | `github.com/no-phux/phux/releases/download/channels/<channel>.json` and its `.minisig`; `api.github.com/repos/no-phux/phux/releases` if that fails | 10 seconds after it opens and once a day | A plain `GET` with curl's or wget's own User-Agent; the path names your channel | Settings → General → **Automatic update checks**, which writes `[update] check`, `PHUX_NO_UPDATE_CHECK=1` in its environment, or [machine policy](./machine-policy.md) `allow-update-check = false` for every user |
| Update check in the desktop app | `github.com/no-phux/phux/releases/download/channels/rune.json`, with the same `api.github.com` fallback; it also runs `phux update --check` for the CLI | At launch and every 6 hours, in an installed app only, never on iPhone | A plain `GET` with curl's User-Agent | Settings → About & Updates: turn off **Check automatically** and the switch that updates phux with the app |
| Linux package repository | `github.com/no-phux/phux/releases/download/repodata/` | Whenever apt or dnf refreshes, on Debian, Ubuntu, Fedora and RHEL hosts where the [install script](./install-options.md#install-script) added it | What your package manager sends | Install with `--no-repo` (or `PHUX_NO_REPO=1`), or remove the repository file |
| Hosts in the sidebar | Each machine you added with `phux host add` | Every 10 seconds while the terminal UI is attached; nothing until you add a host | An authenticated request for that machine's sessions | `[sidebar] hosts = false` |

Downloading an update (`phux update`, or **Install** in the desktop app)
fetches the release archive and its `.sha256` and `.sha256.minisig` from the
same GitHub releases; the file name names your OS and CPU.

## Off until you turn it on

| What | Connects to | When | Sends | Turn it on / off |
| --- | --- | --- | --- | --- |
| [`usage` plugin](./builtin-plugins.md) (plan usage) | `api.anthropic.com/api/oauth/usage`, `chatgpt.com/backend-api/wham/usage`, `cli-chat-proxy.grok.com/v1/billing` | When a client attaches or an agent changes state, at most once every 2 minutes per provider, and only for the agent CLIs you are signed in to | The sign-in token and account id that Claude Code (`~/.claude`), Codex (`~/.codex/auth.json`; its rollout ledger is read locally first) or Grok (`~/.grok/auth.json`) saved, in the headers those CLIs send, with a `phux-usage/<version>` User-Agent. Nothing else. | Off by default, including in the `starter` [distribution](./distros.md). `phux plugin enable usage` / `phux plugin disable usage`. |
| `phux organize` with Jev | `api.typesafe.ai/v1/systemone` | When you run `phux organize`, the **Organize** action (prefix `O`) or the `phux_organize` MCP tool | Per pane: label, title, working directory, agent and state, project and repository identity, checkout path, and current session. Also candidate session names, projects, checkout paths, and up to six pane summaries. Never screen contents; user-info in URLs is masked. | Only with `[organize] jev = true`, which takes its key from `TYPESAFE_API_KEY` or `[organize] jev-key-command`. A key alone turns nothing on. `[organize] offline = true` or `phux organize --offline` keeps it local. |
| Direct device links (iroh) | Public relays `*.relay.n0.iroh.link` and `dns.iroh.link`; UPnP, NAT-PMP and PCP to your router | While `[iroh] enabled = true` (`phux pair --iroh` sets it), and when a device dials an `iroh://` link | The endpoint's public key and its relay, republished every 5 minutes. Sessions are end-to-end encrypted; relays cannot read them. | `[iroh] enabled = false`, or policy `deny-transports = ["iroh"]` |
| Phone notifications | The notification gateway your phone registered, which forwards to Apple | When an agent asks a question, is blocked, finishes, or an action waits for approval, and the phone is not connected | The host id, pane id, kind of event and question id; for the Lock Screen card, only the waiting and working counts. Never pane text, titles or agent names. | Nothing is sent until a phone registers. Policy `deny-transports = ["push"]` |
| Relays, hubs and remote machines | The hosts you configure with `phux relay connect`, `phux host join`, `phux host add` or SSH | While configured | phux sessions, encrypted | Remove the entry; see [Remote machines](./remote.md) |
| `phux host add --install` | On the remote machine: `phux.sh/install`, then GitHub releases | Only with `--install` | What the install script sends | Leave out `--install` |
| Plugin and theme installs | The Git URL you give; `owner/repo` means `github.com/owner/repo` | `phux plugin install`, `phux plugin update`, `phux theme install` | Git's own requests | Install from a local folder |
| Tailscale | Nothing from phux; it runs your local `tailscale` command | `phux pair`, `phux doctor`, `phux host discover` | — | Policy `deny-transports = ["overlay"]` |

<a id="phux-rune-on-iphone"></a>

## The mobile app on iPhone

- **Find your computer** starts a Tailscale node inside the app while that
  screen is open, and signs in through Tailscale. Its log upload is off.
- **Dictation** uses Apple's speech recognition, on the device when the device
  and language support it.
- **The Lock Screen card** sends its Apple push token to the notification
  gateway built into the app, if the build has one.

## Links phux prints

phux never contacts `phux.sh`. A pairing link `https://phux.sh/connect?...`
is only a format: if you open one in a browser, phux.sh receives the part
before `#` (the address, name and certificate fingerprint), not the token
after it.

## Turning it off for a machine

An administrator can block remote access, relays, iroh, phone notifications,
Tailscale lookups and the update checks of the terminal UI and the Blood
desktop app for every user with the [machine policy](./machine-policy.md). The policy does not cover the older
desktop app's update check, `phux organize` or Git installs; `phux organize` stays
local unless a user sets `[organize] jev = true`.
