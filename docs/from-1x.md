---
group: automate
order: 1.8
---

# Coming from phux 1.x

## Commands that are gone

Each says so, and what to do instead:

| phux 1.x | phux 2.0 |
| --- | --- |
| `api`, `terminal`, `resource execution` | [`phux spawn --retain --idempotency-key`](./durable-terminals.md) opens a terminal only once and keeps it when its program ends, and `phux resource wait` waits for that end. `phux --capabilities --json` lists what this phux does |
| `process` | `phux spawn --retain -- COMMAND` runs a program in a terminal that stays when it ends |
| `fleet` | [Another computer can start one command](./remote-reference.md#letting-another-computer-start-one-command) that you chose. `phux ls --all` shows what runs on the others |
| `--share-only` of `phux host ticket` and `phux host join` | `phux pair --only SHARE` prints a link to one [share](./share.md) |
| `pane link` | `phux://pane/@N`, with [the number of the pane](./targets.md) |
| `perf` | `phux status` and `phux doctor` |
| `doctor --reboot` | `phux restore --dry-run` |
| `agent doc` | [`phux show`](./resource-kinds.md#show-a-file-or-a-page) shows a file or a page. A program shows its own with [a creator](./creators.md) |
| `agent tree` and `surface`: `open`, `publish` | [A creator](./creators.md) |
| `agent surface follow`, and `agent tree follow` without `--until` | `snapshot` prints what is there now. `agent tree follow --until TEXT` waits for a text |
| `agent tree click` with `--pixel` or `--wait-until` | `agent tree click` activates the element |
| `agent page mirror` | `phux spawn --app chrome --browser URL` |
| `agent respond-question`, `question-receipt` | `phux agent questions` and `phux agent answer` |

What these kept on disk stays where it is, untouched.

## Not in phux 2.0 yet

These say so, and `phux update --channel stable --version v0.194.0`
goes back to phux 1.x, which has them:
[your 1.x sessions are as you left them](./recovery.md).

| Command | Was for |
| --- | --- |
| `credentials` | Handing 1Password secrets to one local command, once a person approved it |
| `--acp` of `phux launch` | [An agent without a terminal](./acp.md) |
| `agent display`, `agent app` without `--browser`, `mirror` of `agent tree` and `surface`, `agent surface standing` and `targets` | Graphical programs, and whole screens |

## Missions and projects

[Missions](./organization.md#missions) and [projects](./projects.md) are made
anew. `phux mission import` brings the tasks that 1.x kept on this computer, and
leaves them there too. Projects say [what is other there](./projects.md#from-phux-1x).
Of missions, these did not come along:

| phux 1.x | phux 2.0 |
| --- | --- |
| A keeper that started the next task by itself, up to a limit | `phux mission start N`, by a person or an agent |
| A worktree for each task | `phux worktree new BRANCH`, then `mission start N -c FOLDER` |
| Stored states, revisions and operation ids of a task | What its block does is read from the block |
| `.phux/mission.toml`, `mission edit` | The words of a task stay as they were added; `drop` it and add another |
