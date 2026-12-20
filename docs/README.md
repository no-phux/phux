---
group: start
order: 9
slug: docs
---

# All docs

For a flag, default, or shortcut, start with the [reference](#reference).
For a failing session, start with [troubleshooting](./troubleshooting.md).
These pages track `main`; `phux --help` describes your installed version.

phux is a server, a CLI and terminal UI, a desktop app (macOS, Linux), a
mobile app (iPhone, Android) and a browser client; [Clients](./clients.md)
compares them.

## Get started

- [Overview](https://docs.phux.sh/overview): start a shell, detach, and return to it.
- [Install](./install.md): install, update, and remove phux and the desktop app.
- [Getting started](./getting-started.md): the first ten minutes, in the desktop app or a terminal.
- [Concepts](./concepts.md): server, sessions, panes, targets, and what survives a restart.
- [phux vs tmux, Herdr, cmux, and OpenCode (Rune)](./compare.md): which one fits the job.
- [Performance](https://docs.phux.sh/performance): compare measurements for phux, tmux, Herdr, and cmux.

## Workflow guides

- [Arrange panes](https://docs.phux.sh/arrange-panes): split, swap, move, and resize panes from a script.
- [Run a command in a pane](https://docs.phux.sh/pane-command): collect output and check the exit status.
- [Projects](./projects.md): start a session from a recipe in a repository.
- [Conversations](./chat.md): invite a person or agent and check message delivery.

## Customize

- [Configuration file](./config.md): location, layers, reloads, and moving from another multiplexer.
- [Key bindings](./keys.md): change the prefix, rebind, and unbind.
- [Themes](./themes.md): install, pick, and write colour themes.
- [Status bar and sidebar](./status-bar.md): what they show and how to change it.
- [Hooks](./hooks.md): run a command when something happens.
- [Distributions](./distros.md): curated defaults, including Omarchy.

<a id="automate"></a>

## Agents and automation

- [Using phux as an agent](./agent-quickstart.md): drive sessions and panes from code.
- [Scripting](./scripting.md): snapshot, send keys, run, wait, JSON output.
- [Coding agents](./agents.md): agent state, setup, the MCP server, and mail.
- [ACP sessions](./acp.md): run an agent over the Agent Client Protocol.
- [MCP tools](./mcp-tools.md): look up required and optional parameters.
- [JSON results](./json-results.md): interpret command output and decide when to retry.
- [CLI results](./cli-results.md): read pane, session, execution and diagnostic fields.
- [Configuration results](./config-results.md): read `phux config` reports, provenance and effective limits.
- [OpenCode](./opencode.md): install the plugin, reconnect to a shell and remove the integration.
- [Agent waiting](https://docs.phux.sh/agent-waiting): find panes that need a response.
- [MCP for agents](https://docs.phux.sh/terminal-mcp): connect an agent to terminals or the read-only docs server.
- [Examples](../examples/README.md): small runnable programs.

<a id="machines-and-clients"></a>

## Remote and mobile

- [Remote machines](./remote.md): pair devices, connect over QUIC, and configure relays.
- [SSH](./ssh.md): sign-in, host keys, and port and agent forwarding.
- [Tailscale and SSH](https://docs.phux.sh/tailscale): discover machines on your tailnet.
- [Clients](./clients.md): choose between the terminal UI, the desktop app, browser, and phone.
- [Shares](./share.md): read, write, search, and track revisions in server-managed folders.

## Enterprise and security

- [Security](./security.md): the audit log, held actions, credentials, and organizations.
- [Privacy](./privacy.md): every connection phux makes, and how to turn each off.
- [Managed deployments](./enterprise-security.md): set trust boundaries, investigate access, and revoke it.
- [Machine policy and MDM](./machine-policy.md): deploy a device profile and restrict transports.
- [Network plugins](./network-plugins.md): route traffic through an approved provider.
- [Signed work assignments](./fleet-assignments.md): provision, issue, and recover assignments.

## Reference

The [reference tables](./reference/README.md) come from the CLI and the desktop app's command definitions.

| Find | Look up |
| --- | --- |
| A command or failure | [CLI flags and defaults](./reference/cli.md), [exit codes](./reference/exit-codes.md) |
| A setting or path | [Configuration settings](./reference/config.md), [environment variables](./reference/environment.md), [file locations](./reference/files.md) |
| A shortcut | [Default key bindings](./reference/keys.md), [desktop app shortcuts](./reference/app-keys.md), [actions](./reference/actions.md) |
| A customization point | [Status bar widgets](./reference/widgets.md), [hook events](./reference/hooks.md) |
| A script result | [CLI fields](./cli-results.md), [JSON fields](./json-results.md), [snapshot JSON](./scripting.md#snapshot-json), [JSON errors](./scripting.md#json-output-and-errors), [resource kinds](./reference/kinds.md) |
| An MCP call | [Tool parameters](./mcp-tools.md), [CLI equivalents](./reference/parity.md) |
| A plugin | [Manifest fields](./plugins.md#manifest-fields), [Lua signatures](./lua.md#lua-api-signatures), [network protocol](./network-plugins.md#protocol-v1) |
| A device restriction | [File and profile keys](./machine-policy.md#file-and-profile-keys), [inspect a decision](./machine-policy.md#inspect-a-decision) |

## Plugins and Lua

- [Built-in plugins](./builtin-plugins.md): check what ships with phux.
- [Plugin API](./plugins.md): declare actions, panes, and sidebar sections.
- [Plugin action dialogue](./plugin-dialogue.md): `stdio-v1` actions that pick, ask, and open panes.
- [Lua](./lua.md): run Rex configuration, plugins, and scripts.
- [Maintained plugins](../plugins/README.md): browse the packages.

<a id="build-on-phux"></a>

## Protocols and APIs

- [Build on phux](./building.md): the `--json` CLI, MCP, `phux watch`, and building a client.
- [Program Status Protocol](./program-protocol.md): report status from any program with OSC 7501.
- [Program sequences](./program-sequences.md): the other escape sequences phux reads.
- [Server protocol](./protocol.md): framing, handshake, and changing the wire.
- [Compatibility](./compatibility.md): what an older or newer peer sees.
- [File transfer](./protocol-files.md): moving files and reaching the host.
- [Resource kinds](./resource-kinds.md): trees, surfaces, documents, mirrors, and applications.
- [Private displays](./private-displays.md): GUI apps a pane starts open on a headless sway, not your screen.
- [macOS leases](./macos-leases.md): a throwaway macOS VM, joined as a satellite, to test GUI builds in.
- [Embed phux](./embedding.md): a phux terminal in your own app.

## Help

- [Troubleshooting](./troubleshooting.md): `phux doctor` and known failures.
- [Report a bug](./troubleshooting.md#reporting-a-bug): what to gather and redact.
- [Desktop app diagnostics](../clients/rune/GUIDE.md#what-it-does): the desktop app's logs.
- [Discord](https://discord.gg/dUv5rzdHp): questions and setup help.
- [GitHub issues](https://github.com/no-phux/phux/issues): bugs and proposals.

## Work on phux

- [Architecture](./architecture.md): process model, crates, clients, and rule ownership.
- [Decisions](./decisions.md): the constraints the code keeps.
- [Organization](./organization.md): how the server owns sessions.
- [Organization store](./organization-store.md): durability, and how sessions are restored after a restart.
- [Authority](./authority.md): who may watch or control pages, windows, and displays.
- [libghostty](./libghostty.md): the terminal engine.
- [Design language](./design-language.md): tokens, themes, and brand assets.
- [CLI style](./cli-style.md): words, help pages, errors and output every command shares.
- [Development](./development.md): set up, build, test.
- [CI](./ci.md): the lanes and gates.
- [Releasing](./releasing.md): what ships, and how.
- [Desktop app release recovery](./runbooks/bad-rune-release.md): triage a bad desktop release.
