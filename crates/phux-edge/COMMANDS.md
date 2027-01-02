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
| `--version` | `phux-edge` and which build it is, as `phux --version` says it, in place of JSON. |
| `revoke-satellite -- NAME` | `{"revoked":N}`, how many keys that computer had here. |
| `share-link --socket PATH --block KEY --secs N [--host HOST] -- NAME`, or `--session KEY` | `{"link":"…","credential_id":"…","expires_at":"…","says":[["warn","…"],["info","…"]]}`: a link that shows this one thing, and what a person reads beside it. `--socket` is the server's own, and NAME is only for the words of `says`. Whoever has the link may look, so it is for who asked alone, and never in a log. |

**On the machine policy**, which the edge reads each time, for `phux forward`:

| Words | The answer |
| --- | --- |
| `may-forward` | `{"at":[]}` where ports may be forwarded. With `--agent` it is about lending keys, and with `--from IP` about somebody who connected here from there. |
| `may-forward -- HOST PORT` | `{"at":["IP:PORT",…]}`, where that is, in the order to try. It is for one connection, and whoever asks ends it when the name takes too long. |

What is refused is `{"error":…}` as above: with the code `permission_denied` and exit code 2 where forwarding is turned off,
else with 1. A policy that can't be read or trusted turns it off.

**For `phux doctor`**:

| Words | The answer |
| --- | --- |
| `doctor` | `{"checks":[{"name":"remote-cert","status":"pass","detail":"…","hint":null},…]}`: what `phux doctor` says of the certificates and of who may come in. `status` is `pass`, `warn` or `fail`. `remote-cert-chain` and `browser-cert` are only there when they have something to say. With `--wss IP:PORT`, where the server listens, also `remote-reachable`, for which it dials that for 4 seconds at most. |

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

**The key of a computer.** These write the files of keys and tokens (0600) and who vouches for a server
(`known-authorities`), and never `config.toml`: who asks writes the entry from the answer. An answer has paths, and never
a key or a token; only `ticket` has a code in it, which is what was asked for. NAME is behind `--`. What happens is on
stderr, and nothing with `--quiet`. A link or a code comes on descriptor 3.

| Words | The answer |
| --- | --- |
| `enroll --ssh DESTINATION [--role satellite] [--remote-phux PATH] [--endpoint HOST:PORT] [--quic-port PORT] [--no-service] [--install] [--accept-new-host-key] [--hardware-key] [--quiet] -- NAME` | All that goes into the entry: `name`, `endpoint`, `direct`, `token_file`, `cert_fingerprint`, `client_cert`, `client_key`, `ssh`, `remote_phux`; and `certificate` (`status`, `error`, `credential_id`, `expires_at` in seconds since 1970), `ca_fingerprint`, `supervision`, `tried`, `quic_port`, `warnings`. A satellite has no key and no `certificate`. |
| `enroll-link [--hardware-key] [--quiet] -- NAME` | The same of a link, with `tls_server_name` for a route through a relay. Without `ssh`, `supervision`, `tried` and `quic_port`. Its exit code is 2 for what is no link. |
| `settle [--ssh DESTINATION] [--remote-phux PATH] --fresh CERT [--held CERT] [--held-key KEY] (--recorded or --dropped) [--quiet] -- NAME` | After `enroll` with the status `enrolled`: `{"previous_credential_id":…,"previous_revoked":…,"warnings":[]}`. `--recorded` takes back the key before it, `--dropped` the new one. Without `--ssh`, as after `enroll-link`, `--dropped` removes the files alone, and a warning says that the key is still valid there. |
| `renew [--remote-phux PATH] [--hardware-key] [--quiet] -- NAME` | `client_cert`, `client_key`, `is_hardware_key`, `certificate`, `previous_credential_id`, `warnings`. The new key has the place of the old one there already. Until it is settled, to ask again gives the same one. |
| `settle --renewed -- NAME` | As `settle`. It removes the files of the old key. |
| `ticket [--hub HOST:PORT] [--expires-in SECONDS] [--mail-only] -- NAME` | `name`, `ticket_id`, `expires_at`, `hub`, `ca_fingerprint`, `join_code`, `link`, `enabled`. SECONDS are from a minute to a day. If the entry can't be written, `revoke` of `phux-edge pair` takes back the ticket by its id. |
| `join [--mail-only]` | `name`, `hub`, `server_name`, `ca_fingerprint`, `client_cert`, `client_key`, `credential_id`, `link`. |

**No key goes that an entry names.** `settle` looks at every `[[remote]]` and `[[satellites]]` for the files that would go
and for the certificate that would be taken back, also through a link, another spelling or a copy. If one names any of them, it is refused with 1
and nothing was taken back. With `--recorded` and `--renewed` the entry NAME has to name the new one too. So whoever asks
writes the entry first, and the same pair into each entry that had the old one. A file that no enrollment wrote is never
removed.

**What `phux workload`, `phux policy`, `phux relay` and `phux web` do.** An answer has the finished texts: `document` is what
`--json` prints.

| Words | The answer |
| --- | --- |
| `workload ACTION …`, with the words of `phux workload`, and `--` before an id | `{"document":{…},"prose":["…"],"payload":"…"}`. `prose` is for a person. With a `payload`, which is a certificate, that is what goes to stdout and the prose to stderr; else it is null. What has to be signed comes on stdin. |
| `policy [--explain] [--transport NAME] [--listen] [--host NAME] [--peer IP:PORT]` | `{"document":{…},"lines":["…"],"explained":["…"],"warnings":["…"],"summary":"…","is_trusted":true}`, and 0 also where the policy is not to be trusted. `lines` and then `explained` are for a person. `summary` is the line for `phux status`, and null without a policy. |
| `relay run --listen IP:PORT [--max-conns N]` | Nothing: it is the relay until it is ended, and what it says is on stderr, with its log (`RUST_LOG`, `PHUX_LOG`). |
| `relay pair --route NAME` | The document of `phux relay pair --json`, with the token, which is shown this once. |
| `relay connect [--cert-fingerprint FP] -- HOST:PORT`, with the token on descriptor 3 | `{"relay":"…","token_file":"…","cert_fingerprint":"…"}`, the entry for `[[connector]]`. The fingerprint may be null. |
| `web --socket PATH --page PATH [--port PORT] [--session NAME] [--no-open]` | Nothing: it is `phux web` until it is ended. Whoever wants it has to become this program, as the server goes by the process that connects, and the door ends with its terminal. The page is a directory, or the one file that phux carries. |

**Mail and claims** for another computer are in [mail.md](mail.md).

`phux host add` first looks whether the entry that is there still answers, and then does nothing more. `enroll` does not
look, so whoever asks has to: `probe` says it.
