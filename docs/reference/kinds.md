# Resource kinds

Built-in block creators, their flavors, and what each method needs.

<!--
GENERATED FILE - do not edit. A unit test byte-compares this page
against `phux gen-reference-docs` output and fails on any drift, so
hand edits do not survive. Regenerate with `just docs-gen`.
-->

`phux --capabilities --json` lists these declarations in `kinds.creators` with `built_in: true`. If a local server answers, `kinds.server_answered` is true and the creators that others wrote follow with `built_in: false`.

A method needs the verbs beside it ([who can do what](../authority.md)). A creator written by you says the same of its own ([write a creator](../creators.md)).

| Creator | Flavor | Verb | Methods |
|---|---|---|---|
| `phux.agent` | `session` | `BIND+INPUT` | `add` |
| `phux.agent` | `session` | `INPUT` | `tell`, `stop` |
| `phux.agent` | `session` | `OBSERVE` | `read` |
| `phux.chat` | `chat` | `INPUT` | `phux.tell/1` |
| `phux.chat` | `chat` | `INPUT+ORGANIZE` | `add`, `remove` |
| `phux.chat` | `chat` | `OBSERVE` | `read`, `text` |
| `phux.mission` | `board` | `CREATE+INPUT+ORGANIZE` | `start`, `auto`, `auto_add` |
| `phux.mission` | `board` | `INPUT+ORGANIZE` | `take`, `done`, `reopen`, `brief`, `auto_off` |
| `phux.share` | `folder` | `INPUT` | `share.write`, `share.edit`, `share.move`, `share.remove`, `share.restore` |
| `phux.share` | `folder` | `OBSERVE` | `share.list`, `share.read`, `share.grep`, `share.changes` |
| `phux.terminal` | `shell` | `BIND` | `answer` |
| `phux.terminal` | `shell` | `BIND+INPUT` | `ask`, `unask`, `notify`, `conversation`, `report` |
| `phux.terminal` | `shell` | `INPUT` | `clipboard` |
| `phux.terminal` | `shell` | `INPUT+SIGNAL` | `signal`, `end` |
| `phux.terminal` | `shell` | `OBSERVE` | `ports`, `GET_SCREEN`, `text` |
| `phux.terminal` | `command` | `BIND` | `answer` |
| `phux.terminal` | `command` | `BIND+INPUT` | `ask`, `unask`, `notify`, `conversation`, `report` |
| `phux.terminal` | `command` | `INPUT` | `clipboard` |
| `phux.terminal` | `command` | `INPUT+SIGNAL` | `signal`, `end` |
| `phux.terminal` | `command` | `OBSERVE` | `ports`, `GET_SCREEN`, `text` |
| `sh.phux.document` | `document` | `INPUT` | `write` |
| `sh.phux.document` | `document` | `OBSERVE` | `text` |
| `sh.phux.page` | `page` | `INPUT` | `navigate`, `back`, `forward`, `reload`, `click`, `drag`, `type`, `paste`, `key`, `scroll`, `write`, `find` |
| `sh.phux.page` | `page` | `OBSERVE` | `copy`, `tree`, `look`, `text` |
| `sh.phux.window` | `app` | `INPUT` | `copy`, `tree`, `click`, `drag`, `type`, `paste`, `key`, `scroll` |
| `sh.phux.window` | `app` | `OBSERVE` | `look` |
| `sh.phux.window` | `window` | `INPUT` | `copy`, `tree`, `click`, `drag`, `type`, `paste`, `key`, `scroll` |
| `sh.phux.window` | `window` | `OBSERVE` | `look` |
| `sh.phux.window` | `screen` | `INPUT` | `copy`, `click`, `drag`, `type`, `paste`, `key`, `scroll` |
| `sh.phux.window` | `screen` | `OBSERVE` | `look` |

On Linux, `sh.phux.window` also offers `env` and `ends_with` on `app` for private screens. On macOS, `app` uses the person's screen and requires the `window` class. `window` is one window that is open already, which only macOS shows, and requires that class too. On both systems, `screen` requires the `display` class.
