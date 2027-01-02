# Mail and claims for another computer

The mail and claims of a computer are in a work store, which one process alone writes, its keeper. A computer that joined another
one (`phux host join`) uses the store there. The command line has no network of its own, so it asks `phux-edge`, which
answers with one line of JSON, or with `{"error":{"code":…,"message":…,"hint":…}}` and an exit code that is not 0.

| Words | The answer |
| --- | --- |
| `mail-to-hub --within MS [--dials MS]` | `{"hub":"HOST:PORT","reply":"…"}`: what the work store of the hub that this computer joined said to the one line on stdin, as it came. `--dials` is how long the way there may take, 5 s at most. `{"hub":null}` where it joined none, and nothing was asked then. The error `hub_not_asked` says that the hub was not reached or turned this computer away, and that nothing was sent, and `hub_lost` that it was asked and went away before it answered. The caller keeps its end open and says nothing more: when it closes, this gives up, and nothing is taken there for somebody who is gone. |
| `joined` | `{"joined":["box",…]}`: the computers that joined this one and whose key still counts. Mail to another one reaches nobody. |
