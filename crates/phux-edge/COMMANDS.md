# What the command line asks of `phux-edge`

The command line has the words, the questions, the settings and the list of computers. What touches a key or a network
it asks for here, with one call for each. `pipe` and `is-old` for a computer that was added are in the
[README](README.md).

**By address.** A server that nobody added is reached with `pipe` too, which then needs no record. It goes on as for one that
was added, and it never asks either. One that is not known by a key is refused, as `phux attach` does.

| Words | The way |
| --- | --- |
| `pipe --quic HOST:PORT [--cert-fingerprint FP] [--tls-server-name ROUTE [--ca-fingerprint SHA256]]` | QUIC. With a route it goes through a relay to the server that has this authority. |
| `pipe --ws URL [--cert-fingerprint FP] [--tls-server-name NAME]` | WebSocket. |
| `pipe --ssh [USER@]HOST [--remote-phux PATH] [--start]` | The bridge over ssh. Only with `--start` is a server started there. |

**On the terminal**, where ssh may ask. These say on stderr what goes wrong, with the exit codes of `phux`, and the last
line on stdout is the answer:

| Words | The answer |
| --- | --- |
| `sign-in --ssh [USER@]HOST [--remote-phux PATH] [--udp-ports MIN-MAX]` | `{"way":"quic","at":"HOST:PORT","cert_fingerprint":"…","token":"…"}` once the listener that was opened there has answered, else `{"way":"ssh","why":"…"}`. The token is for who asked alone, and never in a log. |
| `sign-in --remote COMPUTER [--no-enroll]` | What the computer is called, which was added if it was not there. |
| `start COMPUTER` | None. Its server is started over ssh, as it is set up there. |

**On the records**, with one line of JSON as the answer, or `{"error":{"code":…,"message":…,"hint":…}}` and an exit code
that is not 0:

| Words | The answer |
| --- | --- |
| `revoke-satellite -- NAME` | `{"revoked":N}`, how many keys that computer had here. |
| `share-link --socket PATH --block KEY --secs N [--host HOST] -- NAME`, or `--session KEY` | `{"link":"…","credential_id":"…","expires_at":"…","says":[["warn","…"],["info","…"]]}`: a link that shows this one thing, and what a person reads beside it. `--socket` is the server's own, and NAME is only for the words of `says`. Whoever has the link may look, so it is for who asked alone, and never in a log. |

**On other computers**, with the same kind of answer:

| Words | The answer |
| --- | --- |
| `probe -- NAME ENDPOINT` | `{"answers":true,"why":null}`, or `false` and why not. It dials that address (`quic://HOST:PORT`) once with the token, the pins and the key that NAME has now. |
| `run --ssh DESTINATION -- COMMAND` | `{"code":0,"signal":null,"stdout":"…","stderr":"…"}`, whatever became of the command there; 255 is that of ssh. COMMAND is one word, for the shell there, and reads what this reads, which is 64 KiB at most. 1 MiB of each output is kept. |

A token for an address comes in `PHUX_EDGE_TOKEN`, and a link from `phux pair` in `PHUX_EDGE_CODE`, never in the words,
which every program here can read. Both are out of the environment before ssh or anything else is started. A word that is
not known ends it with 2, and nothing was done.

**`phux-edge pair`** is for all that gives somebody a way in or takes one back, one line after the other:
[pair.md](pair.md).
