# @phux/pi

A pi extension that gives the agent tools over phux terminals and tells phux
what the agent is doing.

```sh
pi install npm:@phux/pi
```

For a trusted source checkout, build the shared runtime and install the local
dependencies first (see [Development](#development)). Then
`pi install ./integrations/pi` loads that checkout outside the repo;
`.pi/settings.json` loads it inside the repo.

`phux` must be on `PATH` with a running local server. The extension reads
`PHUX_SOCKET` to find a non-default socket and `PHUX_TERMINAL_ID` (set inside
each pane) to know its own pane.

## What it adds

Use `/phux` to pick a pane, `/phux-status` to check it and `/phux-attach`
to print the command that opens it in your terminal.

`phux_list` shows all resources. Use terminal tools for shells and document
tools for trees and images. `wrong_resource_kind` names the tool to use.

At each user turn it appends a short fleet context (panes and their agents)
unless `PHUX_CONTEXT_AWARENESS=0`. It reports pi's lifecycle to phux as an agent
session stream, so the pane shows as `working`, `blocked`, or `done` in the
sidebar and to `phux agent wait`. `PHUX_AGENT_TRANSCRIPT=0` turns transcript
records off; `=full` adds tool output.

Inside a phux pane it waits for the pane's mail (`phux mail wait --lease`) and
adds each message to the conversation with `pi.sendMessage` as a `phux.mail`
follow-up that starts a turn when pi is idle. Nothing is typed into the pane.
With this integration installed, `phux chat run NAME -- pi` also receives mail
outside a pane: the CLI validates `PHUX_CHAT_RECORD` and selects its inbox
without changing the generic address or claim holder.

## Safety

Input and destructive actions resolve the target first and refuse pi's own pane
and any selector broader than one exact pane. Kill and destructive signals
require `confirm: true` and check every member of a group before destroying any.
Nothing here emulates a verb the installed `phux` lacks; an old binary fails the
call rather than approximating it.

Input leases (`phux take`) are not exposed: a one-shot CLI call's lease ends
when the call does, so there is no durable form a tool could offer.

## Development

From the repository root:

```sh
npm --prefix integrations/runtime ci
npm --prefix integrations/runtime run build
cd integrations/pi
npm ci
npm run gates                        # typecheck, tests, pack and load checks
PHUX_PI_REAL_SMOKE=1 npm run smoke:real   # against a real phux, opt in
```
