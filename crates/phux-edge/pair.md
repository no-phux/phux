# `phux-edge pair`

For `phux pair`, and for all else that gives somebody a way in or takes one back. It has one end of a socket pair as
descriptor 0, as `pipe` has it. Whoever has the other end writes a line of JSON, it answers with one, and so on until
that end closes. Only this way has tokens and links in it: nothing of them is in an argument, the environment, an output
or a log, so here they may stand in the answer. stdout and stderr stay empty, and what there is to say is in `warnings`.

An answer is an object, or `{"error": {"code": ..., "message": ..., "hint": ...}}`, and the next line is read as before.
A line that can't be read ends it without a word, and so does one of more than 64 KiB or one with a word that is not
known. `tokens` is always a whole path. Durations are seconds, and times RFC 3339 as `phux pair ls --json` has them,
where it does not say otherwise.

What gives somebody a way in (`ticket`, `mint`, `rotate` and an `answer` with `true`) is refused where the machine's
policy turns pairing off, whatever was asked before. What takes one back is not.

| Line | Does | Answer |
| --- | --- | --- |
| `{"allowed": null}` | `MachinePolicy` on `Feature::Pairing` | `{}`, or the error `permission_denied` with `REMEDY` |
| `{"store": {"tokens": P}}` | `TokenStore::load`, changes nothing | `{}` |
| `{"addresses": {"names": true}}` | `overlay::detect`, and with `names` also `detect_magic_dns` | `{"overlay": ["100.64.0.2"], "magic_dns": {"name": "…", "addresses": ["…"]}}`; `magic_dns` may be `null` |
| `{"certificate": {"cert": P or null, "make_for": ["100.64.0.2"] or null, "covers": ["…"]}}` | `resolve_certificate_paths`; with `make_for` `ensure_server_identity`, unless it is the operator's | `{"cert": P, "key": P, "exists": true, "fingerprint": "AB:…", "authority": "sha256:…", "uncovered": [], "warnings": []}`; what can't be read is `null`, and a fingerprint that can't be read is in `warnings` |
| `{"may_in_browser": "look"}` | `tickets::may_in_browser` | `{}` |
| `{"ticket": {"tokens": P, "guest": {"host": KEY, "block": KEY, "called": "…", "may": "look", "name": null} or null, "browser": false, "lasts": 86400 or null}}` | `mint_enrollment_ticket`, `tickets::invite` or `invite_to_browser`. `lasts` is how long what comes of it lasts, and the usual time without it | `{"id": "t-…", "secret": "…", "expires_at": 1767225600}` |
| `{"mint": {"tokens": P, "replace": "HEX" or null, "expires_in": 900 or null, "first_use_in": 600 or null, "ticket": "t-…" or null, "guest": false, "confirm": false}}` | `mint_pairing_bundle` after its ticket: the credential, `came_with` for a guest, `hold` with `confirm`. Where it fails, the ticket is withdrawn, and the credential too if it can't be held | `{"id": "…", "generation": 1, "token": "…", "expires_at": null, "first_use_by": "…", "warnings": []}` |
| `{"end_guest": {"tokens": P, "id": "t-…"}}` | `tickets::end_guest` | `{"newly": true}` |
| `{"list": {"tokens": P}}` | `list_credentials`, `tickets::guests` | `{"credentials": [{"id", "issued_at", "last_seen", "revoked", "generation", "expires_at", "link_expires_at"}], "guests": [{"id", "name", "block", "called", "may", "status", "expires_at", "credential_id", "bearer_id"}] or null, "why_no_guests": null}`; `guests` has the rows that `--json` has today |
| `{"prune": {"tokens": P, "unused_for": 3600}}` | `prune_unused` | `{"revoked": ["…"], "durable": true}` |
| `{"rotate": {"tokens": P, "id": "…", "overlap": 300}}` | `rotate_credential` | `{"id": "…", "generation": 2, "token": "…", "durable": true}` |
| `{"revoke": {"tokens": P, "id": "…"}}` | as `run_pair_revoke` picks by the id | `{"kind": "token", "durable": true}`, `{"kind": "certificate", "newly": true, "revoked_at": 1767225600, "revoked_at_text": "…", "generation": 3}`, `{"kind": "ticket", "newly": true}` or `{"kind": "guest", "newly": true, "name": "…", "called": "…"}` |
| `{"claims": null}` | `tickets::claims` | `{"claims": [{"ticket", "code", "bearer", "claimed_at", "approved"}]}`, `claimed_at` in seconds since 1970, `approved` may be `null` |
| `{"answer": {"tokens": P, "ticket": "t-…", "approve": true}}` | `confirm::answer`, for the claim on that ticket | `{"answered": true}`; `false` when somebody did before |
| `{"opens": {"url": "wss://…"}}` | `certificate::state` and `opens` with `[browser]` of the config | `{"opens": "yes", "untrusted", "unknown_issuer", "where_known", "asks_for_one" or "unknown", "why": null, "certificate": "off", "trouble" or "ready", "name": null}`; `why` is that of `unknown`, `trouble` is in `certificate_why` |

A yes to a claim that nobody waits for any more is none: it is refused in the store, and `answered` is `false`. What the
server listens on, a restart, `config.toml`, the link, its QR and all words for the person are the command line's.
