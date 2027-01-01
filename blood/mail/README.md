# Mail and claims

The letters between agents and their claims on paths are in one SQLite file for each state folder,
`work/work-v1.sqlite`, schema 3. Only one process opens it: the keeper, which phux starts by itself. The Rust program has
the same file, lock, socket and lines, so either can go on where the other stopped.

## Asking

A command calls `phux.work.asks(request, patience)` in `blood/cli/link/work.blood` and gets a `mail.Reply`, or a `Wrong`
with the `phux.Refusal` to fail with. It starts a keeper when none answers, or asks the hub when this computer joined one.
It also does all the repeating, so nobody who calls it repeats anything.

- The keeper listens on `work-HASH.sock` in the runtime folder; the hash is that of the path of the store. It ends after ten
  minutes without a request. Its errors are in `keeper.log` beside the store.
- Each connection has one line of JSON and one answer: `{"build":"2.0.1/keeper-9","request":{"op":"read_mail",…}}`, then
  `{"result":"mail","value":[…]}`. The fields are those of `Request` and `Reply` in [`request.blood`](request.blood).
- A keeper of another build does nothing, says `stale` and leaves. The client then starts its own and asks again.

| Request | Answer | Asked twice |
| --- | --- | --- |
| `SendMail` | `Sent` | It is sent once. `operation_id` names it: the same id with other words is refused. |
| `ReadMail` | `Mail` | Harmless with `mark_read: false`. Otherwise the letters are read, and no longer new. |
| `AckMail` | `Acked` | Harmless. |
| `WaitMail`, `WaitLeasedMail` | `Mail` | It takes letters, so the next wait gets others. |
| `ReleaseMail`, `SettleMail` | `Released` | Harmless: 0 the second time. |
| `TakeClaim` | `Outcome` | Not safe: an own claim is in the way too. `conflict` is an answer and no fault. |
| `RenewClaim` | `Claims` | Harmless. `holder` and `fence` name the claim. |
| `ReleaseClaim` | `Released` | Harmless: 0 the second time. A fence never comes again. |
| `Claims` | `Claims` | It only reads. |

## Waiting

Only letters are waited for. The keeper holds the answer until there is a letter that nobody read or took, the time is over
(an hour at most, and the answer is then an empty list), or the caller hangs up. Use `phux.work.waits(ms, lifeline)`. When
`lifeline`, an open file such as 0, closes first, the wait fails and nothing was taken. A lease lasts 60 seconds and is
settled by its receipt; without that the letters come back by themselves. Who can't pass on what it took releases it.

## Who writes

The keeper believes the address that it is given. Who a command speaks as is decided in `blood/cli/link/who.blood`:
`meant` for a letter that is sent, `checked` for all that takes or changes something, and `of_hook` for the hook of an agent.
For a letter from a computer that joined, the edge puts the name of that computer before the sender.

## When it did not work

`phux.work.of_fault` has the code, exit and advice for each `mail.Fault`. What may be tried again:

- `mission_busy`: yes, nothing was done.
- `mission_store` from a `Keeper` fault: the write may be there. Send a letter again with the same operation id. Look at
  `claim list` before taking a claim again.
- `caller_unknown`: yes, nothing was done. All others say what is wrong with the request.
