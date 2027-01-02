# opencode-talk

Chat with OpenCode in phux in place of its terminal: read what was said, write to
it, answer what it asks and stop it. Both show the same session, so you can change
between them at any time.

It ships with phux and is on. It runs only while somebody looks at a conversation
with OpenCode or wants something of it, one program for each, and ends half a
minute later. Without OpenCode nothing runs.

It needs OpenCode 2 and
[phux's plugin for OpenCode](../../docs/opencode.md), which says which session a
pane has. An OpenCode with a server of its own (`--standalone` or `--server`) has
only its terminal.

## Turning it off

```sh
phux plugin disable opencode-talk
```

OpenCode then has only its terminal in phux, and phux doesn't connect to it.

## What it reaches

OpenCode runs a service on your computer and writes its address and password in
`~/.local/state/opencode/service.json`, or below `XDG_STATE_HOME`. The program reads
that file when it is yours and nobody else can write it, and connects to no address
but one of this computer. It keeps nothing.

The program is in `blood/opencode`. It uses only what any plugin can:
[`[[talks]]`](../../docs/plugin-talks.md) of this manifest. A plugin of yours with
`provider = "opencode"` takes its place.

## Testing

`blood test .` in `blood/opencode` tries it on a made-up service. With the real
OpenCode and a made-up model:

```sh
just agent-real opencode target/blood/phux --chat
```
