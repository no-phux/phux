---
group: start
order: 9
slug: docs
---

# All docs

These guides follow `main`. For your installed version, use `phux --help`.

[Install phux](./install.md) and [start a session](./getting-started.md).
If something breaks, run `phux doctor` and check [troubleshooting](./troubleshooting.md).

## Get started

| I want to… | Start here |
| --- | --- |
| Choose a setup | [Clients](./clients.md) · [Compare multiplexers](./compare.md) · [Performance](https://docs.phux.sh/performance) |
| Understand what stays running | [Sessions, tabs and panes](./concepts.md) |
| Organize a workspace | [Arrange panes](https://docs.phux.sh/arrange-panes) · [Project recipes](./projects.md) |
| Work with someone else | [Conversations](./chat.md) · [Shared files](./share.md) |

## Customize

[Configuration](./config.md) · [Keys](./keys.md) · [Themes](./themes.md) ·
[Status bar and sidebar](./status-bar.md) · [Hooks](./hooks.md) · [Distributions](./distros.md)

<a id="automate"></a>

## Agents and automation

- **Run agents:** [Pick your agent](./agents.md) · [Claude Code](./claude-code.md) · [Commands and states](./agent-reference.md) · [Find one waiting for you](https://docs.phux.sh/agent-waiting) · [OpenCode](./opencode.md) · [ACP sessions](./acp.md)
- **Give an agent a terminal:** [Agent quickstart](./agent-quickstart.md) · [Connect over MCP](https://docs.phux.sh/terminal-mcp)
- **Write a script:** [Run a command in a pane](https://docs.phux.sh/pane-command) · [Scripting](./scripting.md) · [Examples](../examples/README.md)

<a id="machines-and-clients"></a>

## Remote and mobile

[Connect a machine](./remote.md) · [Remote access in detail](./remote-reference.md) · [Pair a phone](./clients.md#phones) ·
[SSH](./ssh.md) · [Tailscale](https://docs.phux.sh/tailscale) ·
[Private displays](./private-displays.md) · [macOS VMs](./macos-leases.md)

## Enterprise and security

[Security](./security.md) · [Privacy](./privacy.md) · [Managed deployments](./enterprise-security.md) ·
[Device policy](./machine-policy.md) · [Network plugins](./network-plugins.md) · [Signed assignments](./fleet-assignments.md)

## Reference

| Look up | Reference |
| --- | --- |
| Commands | [CLI](./reference/cli.md) · [Exit codes](./reference/exit-codes.md) · [Errors](./scripting.md#json-output-and-errors) |
| Settings | [Configuration](./reference/config.md) · [Environment](./reference/environment.md) · [Files](./reference/files.md) |
| Shortcuts | [In a terminal](./reference/keys.md) · [Desktop app](./reference/app-keys.md) · [Actions](./reference/actions.md) |
| Extensions | [Widgets](./reference/widgets.md) · [Hook events](./reference/hooks.md) · [Resource kinds](./reference/kinds.md) |
| JSON results | [Sessions and panes](./cli-results.md) · [Agents and shares](./json-results.md) · [Configuration](./config-results.md) |
| MCP | [Tool parameters](./mcp-tools.md) · [CLI equivalents](./reference/parity.md) |

## Plugins and Lua

[Built-in plugins](./builtin-plugins.md) · [Plugin packages](../plugins/README.md) ·
[Write a plugin](./plugins.md) · [Interactive actions](./plugin-dialogue.md) · [Lua](./lua.md)

<a id="build-on-phux"></a>

## Protocols and APIs

- [Build on phux](./building.md) · [Embed a terminal](./embedding.md) · [Resource kinds](./resource-kinds.md)
- [Report program status](./program-protocol.md) · [Escape sequences](./program-sequences.md)
- [Server protocol](./protocol.md) · [Compatibility](./compatibility.md) · [File transfer](./protocol-files.md)

## Help

[Report a bug](./troubleshooting.md#reporting-a-bug) · [GitHub issues](https://github.com/no-phux/phux/issues) · [Discord](https://discord.gg/dUv5rzdHp)

## Work on phux

- **Contribute:** [Development](./development.md) · [CI](./ci.md) · [Releasing](./releasing.md) · [Recover a desktop release](./runbooks/bad-rune-release.md)
- **Server:** [Architecture](./architecture.md) · [Decisions](./decisions.md) · [Session organization](./organization.md) · [Storage](./organization-store.md) · [Access control](./authority.md)
- **Interface:** [libghostty](./libghostty.md) · [Design](./design-language.md) · [CLI style](./cli-style.md)
