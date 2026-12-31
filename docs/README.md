---
group: start
order: 9
slug: docs
---

# All docs

Everything we've written, on one page. If you're new, start at the top. If you're
after one exact thing, search is quicker.

## Start here

Read these in order and you know phux. It's one evening at most.

- [Install](./install.md): get phux on your computer
- [Your first session](./getting-started.md): two minutes, start to finish
- [How phux works](./concepts.md): five words that cover the rest
- [Pick your agent](./agents.md): Claude Code, Codex, OpenCode, Pi, Oh My Pi, Grok
- [Who's waiting for you](https://docs.phux.sh/agent-waiting): find the agent that's stuck
- [Agents working together](./agent-quickstart.md): one agent hands work to another
- [From another machine](./remote.md): reach your terminals from anywhere
- [Desktop and phone](./clients.md): the apps
- [When something breaks](./troubleshooting.md): what to check first

## Good to know

Things you'll want once, and then be glad you found.

- [Install options](./install-options.md): apt, Nix, Windows, channels, uninstall
- [After a restart](./recovery.md): what comes back, and what doesn't
- [Compare](./compare.md): coming from tmux, Zellij or Herdr
- [Performance](https://docs.phux.sh/performance): what we measured, and how

## Make it yours

Change the keys, the colours and what happens when.

- [Settings file](./config.md): change one thing and reload
- [Phux Blood](./blood-desktop.md): the new desktop app, on the blood channel
- [In a browser](./browser.md): the same sessions in a tab, and what a link opens
- [Desktop app settings](./desktop-settings.md): fonts, alerts, sidebar views
- [Coming from the old desktop app](./move-desktop.md): what comes along
- [Keys](./keys.md): bind your own
- [Themes](./themes.md): pick one or write one
- [Status bar and sidebar](./status-bar.md): show what you care about
- [Screens, colours and icons](./client-options.md): several screens, one session
- [Projects](./projects.md): open a project with its layout
- [Hooks](./hooks.md): run something when something happens
- [Built-in plugins](./builtin-plugins.md): switch on what ships with phux
- [Write a plugin](./plugins.md): add commands, panes and themes
- [Plugin dialogue](./plugin-dialogue.md): plugins that ask questions
- [Distributions](./distros.md): ready-made setups, Omarchy too
- [Lua](./lua.md): for people with a Rex setup
- [Lua API](./lua-api.md): functions, methods and events

## Scripts and automation

Drive terminals and agents from your own code.

- [Agent commands and states](./agent-reference.md): prompts, mail, claims, approvals
- [Which pane is yours](./which-pane.md): how phux knows who runs a command
- [Run a command in a pane](https://docs.phux.sh/pane-command): get its output and exit code
- [Arrange panes](https://docs.phux.sh/arrange-panes): split, move and swap from a script
- [Scripting](./scripting.md): type, wait, read, watch
- [Name a session or pane](./targets.md): `@7`, `api:logs`, `%reviewer`
- [Durable terminals](./durable-terminals.md): safe to retry from a program
- [Coming from phux 1.x](./from-1x.md): what is gone, and what to do instead
- [MCP for agents](https://docs.phux.sh/terminal-mcp): give any agent a terminal
- [MCP tools](./mcp-tools.md): what each tool accepts
- [ACP sessions](./acp.md): run an agent without its screen
- [Pane and session results](./cli-results.md): JSON fields
- [Workspace results](./workspace-results.md): JSON fields for layout, projects and setup
- [Host results](./host-results.md): JSON fields for diagnostics, services and access
- [Agent, mission and plugin results](./json-results.md): JSON fields
- [Settings results](./config-results.md): JSON fields and limits

## Machines and access

Connect computers and decide who gets in.

- [Remote access in detail](./remote-reference.md): routes, relays, hubs, devices
- [Remote access problems](./remote-troubleshooting.md): usual errors, other VPNs, phones that will not pair
- [Tailscale](https://docs.phux.sh/tailscale): find and add your machines
- [SSH](./ssh.md): port forwarding, keys, opening links
- [Shared files](./share.md): a folder that people and agents work in together
- [Security](./security.md): keys, scopes and approvals
- [Privacy](./privacy.md): every connection phux makes
- [Managed devices](./enterprise-security.md): roll phux out at work
- [Machine policy](./machine-policy.md): switch features off for everyone
- [Network plugins](./network-plugins.md): go through your own proxy

## Reference

Every command, setting and key, generated from phux itself.

- [Commands](./reference/cli.md): every flag
- [Settings](./reference/config.md): every default
- [Keys in a terminal](./reference/keys.md): what's bound out of the box
- [Actions](./reference/actions.md): everything a key can do
- [Status bar widgets](./reference/widgets.md): kinds and options
- [Hook events](./reference/hooks.md): what you can react to
- [Environment variables](./reference/environment.md): what phux reads
- [Files](./reference/files.md): where phux keeps things
- [Exit codes](./reference/exit-codes.md): for scripts
- [Kinds](./reference/kinds.md): for client authors
- [Commands and MCP tools](./reference/parity.md): which matches which

## Build on phux

Put phux inside something of your own.

- [Build on phux](./building.md): choose your way in
- [Report status](./program-protocol.md): one line from any program
- [Escape sequences](./program-sequences.md): titles, questions, clipboard
- [Server protocol](./protocol.md): how clients talk to phux
- [Host operations](./protocol-files.md): files, Git and push
- [Compatibility](./compatibility.md): old and new versions together
- [Resource kinds](./resource-kinds.md): more than terminals
- [Desktop apps](./private-displays.md): an app or a whole screen in a tile
- [macOS leases](./macos-leases.md): a throwaway Mac to test on
- [Embed a terminal](./embedding.md): phux in your own app

## Work on phux

How phux is made, for people who want to help.

- [Development](./development.md): build it and test it
- [Architecture](./architecture.md): how the parts fit
- [Decisions](./decisions.md): what we chose, and why
- [Sessions and execution](./organization.md): what the server records
- [Storage](./organization-store.md): how it's kept safe
- [Authority over pages](./authority.md): who may see and touch them
- [libghostty](./libghostty.md): the terminal engine
- [Design language](./design-language.md): colour, type and status
- [CLI style](./cli-style.md): how phux talks
- [CI](./ci.md): what runs on a change
- [Releasing](./releasing.md): from main to a release
- [Try the desktop app with displays](./runbooks/desktop-displays.md): sleep, lid and monitors, by hand
- [Recover a desktop release](./runbooks/bad-rune-release.md): when one goes wrong

<a id="get-started"></a>
<a id="customize"></a>
<a id="automate"></a>
<a id="machines-and-clients"></a>
<a id="help"></a>
<a id="agents-and-automation"></a>
<a id="remote-and-mobile"></a>
<a id="enterprise-and-security"></a>
<a id="plugins-and-lua"></a>
<a id="protocols-and-apis"></a>

These pages follow phux's main branch. For the version you have, `phux --help` is
always right. Stuck? Ask on [Discord](https://discord.gg/dUv5rzdHp) or
[open an issue](https://github.com/no-phux/phux/issues).
