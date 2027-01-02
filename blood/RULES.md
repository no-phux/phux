# Rules that the tests of the server in Rust hold, and who holds them in Blood

For taking that server out; this file goes with it. What can lose data or let somebody in comes first.
"none" means that no test in Blood holds it. The tests of `crates/phux` (the judge) stay and run against Blood; they are named where they are the only ones.

## What a program or a record says of itself: who may, and what an unknown or missing word means

"both" is the same in Rust and in Blood. No unknown word gives more than the strictest known one.

| Field | Who may | Unknown | Missing | Held in Blood by |
|---|---|---|---|---|
| Ask.answer_by | only a person, or anyone who may type | a person, both | a person, both | rights_tests |
| Ask.answerable | nobody while it is false | - | false, both | rights_tests |
| Ask.until | nobody after it | - | no end, both | announced_tests; judge creators::in_time |
| Ask.form | its creator judges the reply | any reply is passed on, both; an unknown reply to a known form is refused | message refused | agents/asks tests |
| Announce.reach, Block.reach | the owner only, or whoever was granted it | message refused, both | owner only, both | announced_tests, state/rights_tests |
| Announce.acts_for | gives no right, it is only shown | announcement refused, both | "unknown", both | announced_tests |
| Announce.started_by, evidence, party | gives no right | nobody, unconfirmed, both | "unknown", both | trust_tests |
| Announce.again | brings back what was closed here | not a person, both | not asked for, both | announced_tests |
| Announce.clear | - | ignored, both | nothing cleared | announced_tests |
| MethodSpec.need.verbs, class | who has them on the block, or on its session with `on_session` | Blood and Rust leave the method out | declaration refused if empty | declares_tests, rights_tests |
| MethodSpec.effect | no read: the right to type as well, whatever is asked for | Rust: dangerous. Blood: method left out (stricter) | dangerous, both | declares_tests; rights_tests; judge creators::ties |
| MethodSpec.repeat | - | method left out | once, both | declares_tests |
| MethodSpec.names.need | who has it on the named block too | method left out, both | declaration refused | declares_tests, announced_tests |
| MethodSpec.names.ties | who may arrange both blocks, without a class | - | false | declares_tests; judge creators::ties |
| MethodSpec.drives | not while somebody else has the keyboard | - | false; must change something if true | declares_tests |
| BlockCall.confirm | - | - | not confirmed, both | rights_tests |
| Output.watch, Event.need | who has it on the block and on the one it is a part of | output or event left out, both | declaration refused if empty | declares_tests, withdraw_tests |
| Flavor.open_need | who has it where it opens | flavor left out, both | the right to open, both | declares_tests, opens_again_tests |
| Flavor.input_need | who has it, also for answers and the keyboard | flavor left out, both | the right to type, both | declares_tests |
| Declaration.contract, requires | - | refused, both | refused | declares_tests |
| Facts of a flavor | give no right | ignored | declaration refused | declares_tests |
| Act of an input | counts as typing | typing, both | typing | wire/trust_tests |
| A guest's record (kind, until, may, looks, shows) | - | nobody is let in, both | nobody is let in; `until: null` is no end | guests_tests |
| Scope words of a record or a policy | - | record refused, both | no right | state/grants_tests, policy_tests |
| Policy that can't be read or trusted | nobody from outside | forbids, both | - | policy_tests |
| Lease of an earlier server: kind | a person takes it from anybody, a program only from a program | not a person, both | not a person, both | opens_again_tests |
| Who reads options of a command, approves, or says it is away | the owner alone | - | - | approvals_tests, away_tests |
| Notices of a block | who arranges its session, not who has that block alone | request refused, both | on | told_tests |

One difference is left on purpose: while somebody has a right to start that one block, Blood lets only the owner bring other options to it. Rust looks at paired records alone for that.

## Who is let in and what they see

| Rules (Rust tests) | Blood |
|---|---|
| rights: each right asked for, hidden is not there, a class, a guest of one block answers nothing | state/rights_tests, hidden_tests |
| rights/somewhere: told what it may do and never more | state/rights_tests |
| rights/declared, unnamed, notices | told_tests |
| server/shown: a person is told where they were, and nobody else | told_tests |
| rights/stopped: a yes from inside of a block; options of one's own; who only looks | starters_tests, opens_again_tests, rights_tests |
| rights/stopped: one that says nothing holds nobody else back; what a person ended stays ended | came_tests |
| rights/moves, shown_by_link, links | gains_tests |
| rights: what leaves is taken from who types, views, leases | withdraw_tests |
| lease: only a person takes it from a person | opens_again_tests |
| approvals | approvals_tests, approved_tests |
| data: values are for who sees their place | hidden_tests; what a person was shown is not among them: store_tests |
| put: a second person's file is another one; wrong digest | machine/uploads_tests |
| starters (keys that start one block) | starters_tests, who_has_keys_tests |
| listeners: strangers, records that shrink or run out, tokens, tailnet, 1.x | outside_tests, guests_tests, away_tests; the judge: guests, devices, revoked, phone, cut |
| peer: another user is nobody here | address_tests holds the decision; a real second user: `blood-store other` in CI (blood-judge, job `stops`) |
| audit | audited_tests; the judge: audited, held |
| pairing, certificates, relay | stay in Rust in phux-edge and phux-pairing, with their tests |

## Data

| Rules | Blood |
|---|---|
| a commit is there whole or not at all, a lost log, damaged rows, backups, numbers never again | store/*_tests |
| stopping the real program at any write | `blood-store stop`: about 580 stops, in a new store and in one that was in use. A server that answers before it writes is found |
| the lock is not kept by a program that is starting | `blood-store stop`: killed 60 times while programs began, the next server came each time. A start waits for the lock of the socket, of which the same program has a copy |
| a server that crashed keeps its locks until the system has written its crash report. The next one waits for that up to five minutes, and says so; for one that runs it waits three seconds, and names it | config/place/holder_tests; `blood-store report`: a report of eight seconds |
| where nobody says who holds a lock, every one is waited for three seconds: on a Mac, and on btrfs, where `/proc/locks` names another device than `stat`. The lock of the socket is in `/run`, so a store on btrfs loses nothing by it | none |
| two servers that start at once: one store, one server | `blood-store stop`: ten times, one stayed each time, with all that was there |
| a full disk | the judge: full_disk |
| 1.x stores come along as in Rust | came_along_tests (14 made-up stores and three old ones, frozen), old_rows_tests, preview_tests |
| a broken or cut store of 1.x is refused | came_along_tests, store/old_tests |
| handover file whole or refused; what was checked runs; children | came_over_tests (what the published 2.0.2 to 2.1.0 left), handover_tests, upgrades_tests |
| a build is tried first; the way back | tried_tests, takeover_tests; the judge: upgrade, takes_over |

## What is sent, and in what order

From client/written. All of it is in server/order_tests and server/out_tests.

| Rule | Blood |
|---|---|
| a letter, also the first one, goes before what other views put out | order_tests; with a client that reads slowly: conn_tests |
| a view that says little goes beside one that says a lot; the others go on while somebody types | order_tests |
| an answer, a change of the tree and what is about the same block keep their place | order_tests, also for what blocks say of themselves as the host sends it |
| a picture stays behind what came before it; views with pictures take turns | order_tests |
| so much goes at a time, also of one view alone, and the order stays when more waits | order_tests; what the connection holds: out_tests |
| who is cut hears only why, also when the log does not have all it did | out_tests, conn_tests |
| nothing is lost or out of order, in a thousand orders | order_tests. Answers that wait for the log are among them, which Rust did not try |
| what waits for a client that does not read is bounded | out_tests |
| what a forward carries waits for all else, one piece each time | order_tests. When nothing else waits, Blood sends up to 64 KiB of it at once |

## What is true and not stored

From edge/present. All of it is in edge/unseen_tests.

| Rule | Blood |
|---|---|
| seen on one device is seen on all; who is gone shows nothing | unseen_tests |
| an agent that looks clears nothing, and hears of nothing unseen | unseen_tests |
| seen in the future counts until now; a weaker thing hides no stronger one | unseen_tests |
| what a creator says first is no finish; a new run asks and says nothing | unseen_tests, now_tests |
| a silent block is counted by how silent it is, and keeps the computer awake all the same | unseen_tests, awake_tests |
| a part counts as the block it is bound to, and as itself for who may not see that | unseen_tests |
| news of a hidden block is only a number | unseen_tests, follow_tests |

## Creators and their runs

| Rules (Rust tests) | Blood |
|---|---|
| creators/again: a stop is said until the run is over; a run given back while it stops; a start that nobody confirmed; a start of an earlier run; a stop goes to who holds the run | comes_back_tests, proofs_lost_tests |
| creators/again: a program that lost its proof; what the next one took over is given back; who answers for a proof that is not there any more | proofs_lost_tests. In Blood that is a store that lost them: nobody can cancel a proof, and a second program without one is turned away while the first is connected |
| what was closed while a program was away, however much | piled_up_tests |
| creators/late: a slow start is followed by its stop | makers_tests. One difference is meant: what was to stop before its creator heard of it never begins, and is down as not started |
| creators/late: what became of input and answers after the end | verdicts_tests |
| linked: a creator starts, is typed into and ends | terminal/run/run_tests; the judge |
| linked: a creator announces and asks | announced_tests for programs; the ones in the server announce nothing. What is closed leaves no stop: sessions_tests |
| linked: a thousand blocks at once, hundreds carried | linked_tests, with 400 |
| linked: a noisy stream costs nobody else anything | linked_tests for who looks, terminal/run/run_tests and turns_tests for who types |
| linked: a carried run goes on here or in the next server; one that is late keeps no other | terminal/run/carry_tests, unheld_tests; the judge: upgrade |
| linked: an ended run is let go with its block | linked_tests |
| linked: what needs no storing goes on while the store fails | stuck_tests. What creators say of their runs, and what the server changes itself, is tried again each second, in its order, and is down for when it happened. An upgrade tries it once more and is refused if that fails: upgrade_keeps_tests |

## Not looked at closely yet

- Protocol: creators/again, late, linked. Mostly returns_tests, unheld_tests, conn_tests.

- Protocol: client/written (order and size of what is sent). Mostly conn_tests.
- Drawing and counting: edge/present (seen in the future, a weaker thing hides no stronger one, silent blocks): now_tests has only part of it.
