# What holds the switch

`blood/server` and `blood/cli` have the place of phux in Rust on `next`, and are to take it in `stable`, on a word of the owner.
`tools/src/policy/which-phux.test.ts` holds which channel gives out which. Whoever mends one of these takes its line out in the
same commit. `stable` changes when the list is empty.

## To be seen

- Every change to the server, the edge or the command line in Rust that came to main after this port was cut has its
  counterpart here, or a word why it needs none.
- On a Mac: from the released phux to this one and back, with all that runs in it.
- On a Mac: a home as umask 002 leaves it, taken from 2.0.4 straight to this phux by 2.0.4's own `phux update`. There is no way
  back that one time: the log names the folder and the command, and after that command there is one.
- While this phux takes over, every pane stands still and takes no key, as a rule for a second. Old programs that don't answer
  have 30 s for that, all of them together, and then the try with the copy of the store has 30 s. Seen only in a test.
- Before `stable`: a phone or another computer over a slow line (150 ms, 1 Mbit), once over QUIC and once over WSS: somebody types
  beside a program that writes without end, with this phux and with 2.2.1. The edge has buffers of its own. On a socket of the
  same computer both take 2.1 s.
- On a Mac: a window goes on drawing over the upgrade to this phux.
- On a Mac that hides the variables of other programs itself (system protection on): who counts as the person. GitHub's Macs have
  it off, so that was only tried with a stand-in that hides them.
- From a phux in Rust whose saved channel still says `blood` to the build of `next` with this phux, by one `phux update`: phux,
  its server and the desktop app, with the sessions going on, on Linux and on a Mac. Before `next` switches.
- From a build of `next` with this phux back to the `stable` that people have, on Linux and on a Mac.
- On a Mac that a person uses: a dialog that saves, in a tile, gets what is typed there. With another program in front, that one
  gets none of it, and the tile goes on afterwards.
- On a Mac: copying from TextEdit in a tile. On GitHub's Macs macOS asks something in front of it, and it takes no keys then. What
  is typed into it does show there (run 53202566318).
- On a Mac: programs that start late, and a build signed by Apple that keeps the permissions that a person gave.
- Before `stable`, on a Mac: a phux without phux Server.app, as Homebrew installs it. macOS has to count its server as phux and
  not as the terminal that it was started in, as with 2.2.2. Both give that up in the same way, but no Mac has shown it.
- Before `stable`, on a Mac with a person at it: a tile of a program is open, Accessibility is switched on in System Settings, the
  tile is opened again, and somebody types at once. On a Mac of GitHub the first words after the yes never came, though phux
  said that it had typed them. Neither did they with 2.2.2. Look whether macOS has a question in front then.
- Before `stable`, on a Mac: Accessibility is switched off again while such a tile is open. The next key has to be refused in
  words. Nobody has tried it with either phux.
- On a Mac: a managed profile, whose rules bind this phux and its edge as they bind the one in Rust.
- On a Mac: the time until a typed letter is seen, much output at once, and the signed log, each beside the phux that is out.
- `nix build` on a Mac, which can't start the clang for the page yet. If that stays, Nix takes the published file with its
  hash there, and never a build without the sandbox.
- All that `phux` is packed as: Nix, deb, rpm, the archives, and the list of parts (SBOM) with Blood and the edge in it.
- `phux update` from what is out to this one, with a phone, a paired computer, an open question, a page, a chat and mail.
- Both phuxes give the same answers in `just beside-stable`, also for approvals, and for a question with `until`.
- `blood.yml` with its judge, and `server-mac` in `blood-rest.yml`, are green on main, on both Linuxes and a Mac, with its edge
  as small as `build-edge.yml` wants it.
- `switch.yml` is green for the archives that would go out, and the time until a typed letter is seen is no longer than in Rust.
- The signed and notarized archive, marked as downloaded: the phux that is out updates to it. Main's own run sees that after it
  has signed and before it publishes (`mac-upgrade` in `build-cli.yml`), and nobody before: Apple's keys are not given to code
  that isn't on main. A branch tries the same rules with a signature of its own.
- The iPhone app at this server, over QUIC and over WSS, left and opened again.

## To be mended after `next` and before `stable`

What 2.2.2 does and this phux does not yet:

- The log says when a client is dropped because it reads nothing, when a connection is not taken, when another user of this
  computer tries to connect, and when a plugin's startup program can't be run.
- The log says when two plugins read the conversations of one agent and the first counts, and where the
  store is once the server is up.
- Settings that are refused when they are read again are told twice in the log.
- What `phux plugin` says of the plugins ends at 1,024 of them, 8,192 parts or 4 MiB.
- `phux mcp` describes what the tools for mail and claims answer.
- `phux forward -R` with a port that is taken says so without the number of the error, and `-L '*:PORT'` has other words.

To be tried once in both, before `stable`:

- On a Mac: a compiled Lua module that a person's own configuration asks for with `require`. By the rules of the hardened
  runtime macOS should refuse it in this phux and in 2.2.2 alike. Nobody has looked.

What this phux is to do better, whatever 2.2.2 does:

- When the line to OpenCode breaks while it asks and nobody looks at the chat, the question is gone from the list, though OpenCode
  still waits. It is to be looked for again, with an end for when OpenCode is really gone.

Seen once, and not seen again by trying:

- The test `window::nothing_of_a_program_outlasts_its_tile` waited in vain for a browser that it had opened again
  (https://github.com/no-phux/phux/actions/runs/53309290217, job 165099294474). Afterwards it was red in none of 36 runs with this
  phux and in none of 36 with 2.2.2 (https://github.com/no-phux/phux/actions/runs/53316805991).
- `examples_e2e::agent_examples_use_real_output_and_propagate_failures`: a server had no socket within 5 s and had written nothing
  (https://github.com/no-phux/phux/actions/runs/53330289948, job 165164428197). If it comes once more, it is looked into
  before `stable`.
- `way_back::missions::nobodys_mission_is_lost`: a mission board was refused right after its plugin was turned on (the same job).
  The cause is read from the code and not reproduced: what was asked while the plugins were read again did not wait. It does now.

## Goes in with the switch itself

- `packed-device.ts` gives a server in Rust a second to see whose access was taken away. That second goes with that server.
- The docs of the new command `data`, which keeps values for scripts, and of `open`, `call` and `made` under `resource`, which make
  a tile of any kind, use it, and say what an earlier request made.
- The docs of `host.kept`, which says which values of a session a plugin keeps there, by what its manifest declares. A client asks it before it
  ends a session, as its own computer may have other plugins, and a phone has none.
- The docs of what only this phux reads in a plugin's manifest: `command`, `command_default` and `[[keeps]]`. Phux up to 2.1 refuses
  the whole plugin for them, unless it says `manifest = 2`.
- `docs/organization.md` says that missions are a plugin that is off at first, and that `phux plugin enable mission` turns it on.
- The docs of what only this phux does, and the command line for developers that takes the edge ready-made.
- The check of a release's list of parts (SBOM) asks for the edge too.

## If `next` has to go back

The switch of `next` lands as one commit, so that one commit takes it back:

1. Revert that commit on main, and nothing else. Mends to `blood/` stay. The push builds `next` in Rust and gives it out as ever,
   when its checks are green. One of them goes from the `next` that is out, then in Blood, to the new one.
2. Everybody on `next` gets it by a plain `phux update`, on the same channel: the server in Rust goes on with what the one in Blood
   left. Seen once on Linux, with a chat, an open question and a linked computer (`next` of b2f67308dd); still to be seen on a Mac.
3. Who can't wait for it goes back at once: `phux update --channel stable`, or `phux update --rollback` to the phux before the last update.

Never give out an old build again: `phux update` takes no commit that it knows to be older. And until `stable` has switched too, the
server in Rust stays on main whole, builds, and reads what the one in Blood leaves. The judge tries that only with the release in
`.config/released-phux.json`, so whoever changes the hand-over in Rust tries the way back from Blood with that build.

## Decided by the owner, not by a commit

Whether an Intel Mac gets no phux any more, and the word to switch, for each of the two steps.
