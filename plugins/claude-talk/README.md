# claude-talk

Shows what you and Claude Code said in place of its terminal, as phux 2.0 does for
OpenCode. It only shows: you write to Claude in its terminal.

It reads the file that Claude Code keeps of each session, under
`~/.claude/projects/` or `CLAUDE_CONFIG_DIR`. It has no network, starts no Claude and
changes nothing. phux starts it when somebody looks at a conversation, and ends it
half a minute after the last one looks away.

## Turning it on

It is not part of phux and off until you install it, on the computer where Claude runs.
phux there has to be 2.0, from the `blood` channel:

```sh
phux plugin install no-phux/phux/plugins/claude-talk --rev BLOOD
```

It also needs [phux's plugin for Claude Code](../../docs/claude-code.md) from the same
branch, whose hook says which process in the pane is Claude. `claude plugin update` does
not bring it, so take out the one you have, if any, and add this one:

```sh
claude plugin marketplace remove phux
claude plugin marketplace add no-phux/phux#BLOOD
claude plugin install phux@phux
```

Then start Claude again: one that was running before has the old hook. Its pane now has
**Show the conversation**, and Find in This Pane looks through what was said.

`BLOOD` is needed in both until phux 2.0 is on `main`.

Or build it in a checkout with [Blood](https://github.com/anomalyco/blood) and add the
manifest to `config.toml`:

```sh
cd plugins/claude-talk && blood build -o bin/claude-talk
```

```toml
plugins = [
  { manifest = "/path/to/phux/plugins/claude-talk/phux-plugin.toml" },
]
```

`install` gets a small program for your machine from a release of phux and checks it
against `programs.sha256`. There is one for Linux and for a Mac with Apple silicon.

`phux plugin disable com.phux.claude-talk` turns it off.

## What it shows

- What you typed, what Claude said and thought, and its tools with the end of what
  they printed. The last 200 entries; there is more in the terminal.
- What was said before a compaction, but not its summary. What you went back from is
  gone, as it is in Claude. What a subagent said to itself is left out.
- Only the session of the Claude in front. While another Claude runs in the same pane,
  such as `claude -p` started by a tool, the conversation can't be opened.

Anthropic makes no promise about what is in that file. Lines of a kind that this
doesn't know are passed over. When the words are not where they were, it shows an error
in place of the conversation, and the terminal is there as always.

It was tried with Claude Code on Linux. Nobody has tried it on a Mac yet.

## Testing

`blood test .` in this folder tries it on made-up sessions, without phux or Claude. With
the real Claude Code, a made-up key and a made-up service, once it is built:

```sh
CLAUDE=$(command -v claude) cargo nextest run -p phux --test server \
  --run-ignored only -E 'test(claude_code_is)'
```
