# Taking over from an older phux

What a person keeps when the server in Rust goes, which way leads where, and where each way can still turn back.
Tried on 2027-01-01 with the server of this branch in Rust (`0.194.0`, a development build) and `phuxd`, on Linux.

## Before anything else: how the program gets there

- **No released phux can install an archive with `phuxd` or `phux-edge` in it.** `phux update` of every version, 1.x
  too, and `install.sh` refuse an archive with any file but `phux`, `phux-mcp` and the licenses (`RELEASE_BINARIES`,
  `allowed_members`). Decided: **`phux` is one program in Blood, with the command line and `phuxd` in it, and carries
  `phux-edge`** as it carries the terminal client today: in a place in the file, signed by Apple on its own, put in after
  the build ([`blood/inside`](../inside)). This page counts on it, and on this:
  - The edge is unpacked at the start of `phuxd`, not when it is needed, into the folder for this build beside the store
    (`builds.blood`), and compared with the carried bytes before each start of it. So `phuxd` starts the edge of its own
    build also after `phux update` replaced the file. Only a server that has really taken over clears those of others.
  - Linux, x86-64, on 2027-01-01: 72 MB, of which 48 are the place for the edge (33.8 MB), and 25 MB with gzip. `--version`
    takes 4 to 5 ms, with the edge in it or not.
- The server in Rust tries a **copy of `phux` alone in a folder of its own**, and then becomes the installed `phux`. A
  `phuxd` beside the installed one is not beside the copy, and could be another one by the time it is needed.
- It asks that copy four things, and the command line in Blood answers all of them: `--version`; `config
  check`; `PHUX_PROBE_BUILD_KIND=1 phux --version` (`release`, or a release refuses); `PHUX_PROBE_UPGRADE_BLOB=1 phux
  --version` with the file on its input (the four words of `says_version`). To the last one, a program that ends well
  and says none of them counts as a yes. One that crashes, ends with an error or takes 30 s is a no (`preflight_blob`, `wait_until`).

## The ways

| From → to | Goes along | Lost on purpose | A person hears | Today | Proven by |
| --- | --- | --- | --- | --- | --- |
| 1.x → Rust 2.0, first start (`came.rs`) | sessions, tabs, splits, names, folders; pairings, which both read in the same files | programs (they stay in the old server), tags, scrollback, panes elsewhere, documents, missions | `phux`, `status`: what came or why nothing did; a tile says that its program still runs there | works | `server::came`, `migrate/tests`, `line::old`, `tools/src/blood/upgrades.ts` |
| 1.x beside 2.0 | both run. 2.0 listens two ports further on until 1.x is gone for three minutes (half a minute if stopped); `phux --socket OLD` runs the old program (`own_program.rs`) | | `phux update` names what only 1.x has | works | `line::old`, `came`, `listeners/tests/beside.rs` |
| 1.x → `phuxd`, without Rust 2.0 | the same as the first line | the same | the same | **works**: the store that it makes is the one that Rust 2.0 makes, row by row, but for the note that it is `phuxd`'s | `server::came`, `old_rows_tests`, `old_tests` of `blood/store`; both published stores compared with Rust's by hand |
| Rust 2.0 → `phuxd`, running | terminals with programs, screen and history, sizes, leases, what was typed; the store: sessions, tabs, splits, names, tags, grants, receipts. With port/agents and port/plugins also sessions of agents, answers, programs beside the server. Pairings and links are files that the edge reads | what a client was just copying or forwarding | `phux upgrade`, and its windows come back by themselves | **works once the four answers are there** (a counting program and its history went along), but see below | `server::takes_over` |
| Rust 2.0 → `phuxd`, cold (reboot, service, crash) | the store; shells and what may begin again | programs | as after any restart | **works**: tried on a copy first, and a copy of before stays | `made_tests` and `trial_tests` of `blood/store`; five times there and back by hand |
| `phuxd` → `phuxd`, running | as Rust 2.0 → `phuxd` | the same | the same. If the new one can't go on, the one that ran before does | **works** | `one_goes_back_to_the_one_that_ran_before` |
| `phuxd` → Rust 2.0, running | terminals with programs, screen and history, what was typed, chats, shared folders, questions, mail, claims, the tasks of a mission, who was invited; the store | the board of a mission ends, and `phux relaunch` starts it again | `phux update --rollback`, or `phux update` to that version: its windows come back by themselves. What that program can't read is refused first, and everything runs on | **works** with the released 2.0.2 | `server::way_back`, `phone::there_and_back`, `packaging/blood-desktop/stable-update.sh` |
| `phuxd` → Rust 2.0, cold | the store | programs | as after any restart | works: five times there and back, each block still there | by hand |

## Where a person could lose something before this

The last step of an upgrade is one `exec`. The terminals belong to that process: if the new program ends after it, every
program in every terminal ends. Before `takeover.blood`, `phuxd` ended there for reasons that are none:

1. `--quic`, `--listen` or `--connect` among the arguments and no edge beside it.
2. Somebody else has the lock of the socket for 3 s. (Rust goes on without it.)
3. The lock of the store did not come along, or can't be taken over. (Rust waits for 20 s, and opens it anew.)
4. A development build on the usual socket, a path that it finds too long, a state folder that it does not like.
5. The store can't be read, though Rust had it open a moment ago.

And two that lose no program: a home that several computers share (`machines/ID`) is not known here until port/config's
`place` is in, so `phuxd` would begin with an empty store; and the copy of `phux` that Rust tried stays in the temporary
folder after each upgrade, as nobody here removes `PHUX_UPGRADE_SNAPSHOT_DIR`.

A fault in Rust: it starts the new program through an open file that closes itself. If `phux` is a script, the copy
passes every test and the real one can't be read: all programs ended.

## The plan

An old store is only read, or worked on as a copy, until the step called *for good*.

### 1. Rust 2.0 → `phuxd`, everything runs on

| Step | Who | If the new side fails | If the process is killed here |
| --- | --- | --- | --- |
| a. looks at the copy of `phux` | Rust | refuses, goes on | the old one is gone as in any crash; its store is whole |
| b. copies engines ahead, tries them | Rust, `phux --version` | goes on with pictures, or refuses | the same |
| c. stops typing, writes the file, **tries all of e with it** | Rust starts `phux --version`, which reads the file, opens a copy of the store, compares the runs, builds every screen to its last line, and reads the arguments of its parent | refuses, types what waited. Also when it crashes or hangs | the same |
| d. clients hang up, `exec` | Rust | `exec` fails: goes on | the same |
| e. does the same again, and what c can't know: the lock, the socket, the edge, which has to say that it is there. Building the screens and trying the copy of the store is done by another process of `phuxd`, which has the file and the copy and nothing else (`rehearsal.blood`) | `phuxd` | **becomes the old program again**, with the same file, lock, socket and arguments. Also when that other process crashes, hangs or is killed for lack of memory | programs end. The store is as Rust left it: either one starts on it |
| f. keeps a copy of the store for good (below) | `phuxd` | the same: back | the same |
| **g. for good**: opens the store itself, says that the runs are its own | `phuxd` | the same: back, until the store is open and the runs are registered in it. The copy of f stays, as the store may have been written to | programs end; the next start of either one finds the store |
| h. reads the terminals, takes clients in | `phuxd` | | as any crash |

- **No way back after g**, and a way back all through it: until the store is open nothing that Rust has to read was
  changed. The file is read by position, no terminal was read, and the file, the lock and the socket stay open until the
  thread that leads back has heard that all is done. What g itself writes, Rust can read: the format is the same.
- The worst is a crash of the process that has the terminals: nobody goes back, and all programs end. That is why c does
  all of it first, and another process once more in e. What neither covers: a crash in opening the store itself, in
  starting the edge or in reading a chat, which neither builds, or one that comes only the second time. Sessions, tabs and names stay then.
- A **hang** in e to g leads back. A thread of its own waits 20 s for the next thing to be done, so much to take over is
  no hang. The old program gets 30 s to say that it can have all again. For an hour the same program then refuses in c,
  and says how to try it at once and the way with a stop.
- **With no old program**, as after a package manager, `phuxd` does in e by itself what took the other process over 30 s.
  If that one crashed, it goes on beside the store, without the terminals that other processes crashed on.
- **What a killed program leaves**, only the owner can read, and the next start of `phuxd` removes it.
- **A number that is no open file** counts as none. Without the lock the store is locked anew, as Rust does. On the way
  back everything is passed on that is open.
- **Signals** that end a server are watched for before there is a second thread, and the way back gives them free again:
  a Rust server that goes on ends in order on TERM.
- Before it goes back, `phuxd` ends the edge that it started and waits until it is gone, so its ports are free. What it
  opened itself closes with `exec`; only the file, the lock of the store, the socket and the terminals stay open.
- The old program is where `phux update` keeps it for `--rollback`: `.phux-update-backup/phux`, and on a Mac the release
  that ran, in `Versions`, whose name the new one learns while it is tried. If that one is gone it is another one there,
  the newest first. Each is asked first whether it can go on with the file.
  If it is not there, or can't, `phuxd` goes on with every terminal that it can have and a
  store beside the old one. That has the same limit, and three ways, each with less of what may have failed: with a copy
  of the store, with a new one beside it, with a new one beside the socket. To end is the one thing that it never does.
- That must not make two truths. The usual name stays with the old store, always. The one beside it is called
  `v2-TIME.sqlite3`. Such a server refuses to be upgraded, for its next start opens the old store again, and says where
  the other one is, in `phux status` and its log.
- Who was invited by the old store stays invited. With a store beside, the edge never hears which blocks there are or
  which one is gone: it would end all guests and browser links of the old store, for good.
- **Settings that can't be read.** The old program asks `config check` of the new one first, and the trial in c refuses
  too, unless the file has the settings of before (a `phuxd` leaves them there, Rust doesn't). If the file breaks only
  between c and e, `phuxd` goes on, and until it can read the settings it takes the least of everything that they can
  give to somebody else than the owner (`allows_least`), says so in its log, and tells whoever is refused:

  | Setting | Until the file is read again |
  | --- | --- |
  | `defaults.approval-max-pending`, `-total` | nothing waits for the owner's yes: what a grant marks with `?` (`?signal`, `?terminate`, `?input`) is refused at once |
  | `forward.tcp`, `forward.allow` | no port and no socket of this computer is reached |
  | `forward.agent` | nobody uses the ssh keys of a client |
  | `restore.on-start`, `program-resume`, `program`, `trust` | no program starts by itself |
  | plugins | none starts, and none that runs is ended |

  What a grant gives without `?`, and what the machine policy forbids, is not in this file and stays as it is. Mending the
  file and `phux config reload` ends it.
- Never two on one store: the lock goes along open and is never free. Never none reachable: the listening socket goes
  along open, and whoever connects meanwhile waits.
- **Test**: a real server in Rust and the real new program under load. A development build of `phuxd` stops, hangs,
  crashes or is killed at a step that the test names (no release can), with each of the five faults above too. After
  each: who answers, which programs run, no line missing or there twice, and the blocks of the store against those of
  before. Killed ones are then started with `phuxd` and with Rust. Linux first; before the switch the same on a Mac,
  where the server runs from `phux Server.app`.

**When the process itself is killed in the middle** (`kill -9`, no memory, no power, at any step from a to h) there is no way
back, and there never was one: the terminals belong to that process, in Rust and here alike.

| | |
| --- | --- |
| Lost | every program that ran, what it had not saved, what was on its screen, and its history unless `restore.scrollback` keeps lines; what was typed just then |
| Kept | sessions, tabs, splits, names, tags, grants, receipts, pairings, settings; the store is whole at every step, and the copy of before too |
| A person sees | windows lose the server and look for it. `phux upgrade` waits for 30 s and says `no server running at …`, and how to start one |
| The next start | whichever program is installed, old or new, opens the store. Shells begin again in their folders. Anything else is there as *ended*, and runs again when a person says so (`phux relaunch`, Enter in its tile) |

### What was seen

Tried on 2027-01-01 on Linux, with a server in Rust that runs a program that counts each 5 ms, a `cat`, a shell and a `sleep`. `crates/phux/tests/server/takes_over.rs` does most of it again.

| What happens in e to g | Who serves then | Same process | Lines of the program that counts | Without an answer |
| --- | --- | --- | --- | --- |
| nothing | `phuxd` | yes | all | 0.2 to 0.3 s |
| fails at one of six steps | Rust | yes | all | 0.2 to 0.4 s |
| **hangs** at one of six steps, or while the edge starts | Rust | yes | all, from the first to the last | 20.3 s, the limit |
| the edge ends at once, or says nothing | Rust, with its port again | yes | all | 0.4 s, 5.4 s |
| fails at a step, and no old program is there | `phuxd`, with a store beside | yes | all | 0.2 to 0.4 s |
| killed at one of six steps | nobody | | the program is gone | until somebody starts one |
| a guest was invited, and the store beside is used for a while | `phuxd` with the real edge | yes | | the guest comes in there, after the next start, and with Rust again |

How long it takes goes by the history, not by the store (4 MB with 232 blocks). Measured until `phux upgrade` answers:

| Blocks | Lines in each | Server | Trial in c | All of it |
| --- | --- | --- | --- | --- |
| 214, 13 of them in one tab | 2,000 | 193 MB | 0.7 s | 1.8 s |
| 232, 31 of them in one tab | 10,000 | 1.8 GB | 2.8 s | 8.5 s |
| 202 | 50,000, with `history-bytes` at 64 MB | 11 GB | 9.5 s | 27.7 s |

No line was lost. Rust gives the trial 30 s: with about three times the last one it says no there.

### 2. The store at a cold start

The same e to g without a file: copy, check, keep the copy, open. If the store can't be read, it does not start, changes
nothing and names `phux server restore`, as Rust does.

A copy `backups/v2.sqlite3/before-phuxd-TIME.sqlite3` is made **whenever another program than `phuxd` wrote the store
last**, here and in f. `phuxd` notes in the store which generation it registered as last; a later one is somebody else's.
The first of these copies stays for good, and of the others the last three. Half a copy has another name and is removed, and so has
each copy until the store in it was opened and found whole: a damaged one is never offered as the newest backup.
Killed at each step of such a start, the store is there for both programs, with every block
(`a_start_cut_off_anywhere_leaves_a_store_for_both`). By hand: five times there and back, and a damaged store, which
neither program changes.

### 3. `phuxd` → Rust 2.0

- **Running**: no. `phuxd` asks the installed program first, as Rust does, and Rust can't read what it leaves. So nothing
  happens, and the person reads that `phux server stop` and then `phux` begins with that program: sessions, tabs and
  names stay, and the programs end.
- **From `phuxd` to a newer one**, the program to go back to is the `phuxd` that ran before, never Rust: only that one
  knows all that it left. It takes itself along. On Linux its own file stays open until the next one has taken over, so
  there is a way back also when nobody kept a copy. macOS can't start an open file: there the program is kept too, as the
  edge is. Only if that failed the log and the answer of `host.upgrade` (`no_way_back`) say so before anything happens.
  One that came back does not go back to itself: if it can't go on
  either, it goes on beside the store.
- **Its edge** has to be of the same build, and by then the next one lies in its place. So each `phuxd` keeps the edge
  that it starts in `builds/` beside its store, in a folder of its own build (`builds.blood`): a link where the disk
  has links, or else a copy. It starts the edge from there also when that ends after `phux update`. The folders of other
  builds go once a server has really taken over (`who_goes_back_has_its_own_edge`).
- From phuxd to phuxd. A program that can't read the terminals as they are is asked once more, with a picture of each
  (`a_program_with_another_engine_gets_pictures`). A release only becomes another release, and no server but one in
  development becomes a development build. Packaging says it in the finished program: `bun tools/main.ts build-release
  PHUX`. **Without that no release goes to phuxd**, as the Rust server asks the same. On Linux the file that was tried is
  the one that starts, also if another was put in its place. macOS starts no open file, so there it is only compared.
- **Cold**: Rust opens the store that `phuxd` wrote. Tested by writing with one and reading with the other, every kind of
  record. If a later `phuxd` ever writes what Rust can't read, it raises `min_reader`, and Rust refuses and changes nothing.
- If both fail: `phux server restore --from …before-phuxd-…` brings back the state of before. It says that what was
  done since is lost, and keeps the newer store beside it.

### 4. 1.x → `phuxd` (written: `came.blood`, `old_rows.blood`, `old_records.blood`, `blood/store/old.blood`)

As `came.rs`, `old.rs` and `migrate/` do it: a copy of `org/v1.sqlite3` in a private folder is read, never the file
itself, and its server is asked nothing. `came-along.json` is written before the store, as today, in the same format.
Nobody is made to go through Rust 2.0 first. No way back is needed: 1.x keeps all it
has. `preview.blood` says it beforehand.
Killed in between, the next start begins again. All of it has 4 s, on a thread of its own: what takes longer is
left, the server starts, and a person hears why nothing came. The names of makers that changed (`renamed.rs`) are put
right at each start, in one change, but for runs that go on. Tests: the stores of published 1.x versions in `crates/phux/tests/server/old-stores`, `server::came`, and a real 1.x server beside.

### 5. Copies and restore (written: `restore.blood`, `blood/store/bring.blood`)

`phuxd` copies its store each day, as Rust does. `phux server restore` has `--from`, `--empty` and `--from-1x` as in Rust.
The command line asks the person, and `phuxd restore` does it, as that is the program that knows the store: with `--asks`
it only says what it would do. Once both are one program, that needs no process of its own.
