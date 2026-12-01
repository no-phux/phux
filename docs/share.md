---
group: connect
order: 2.5
---

# Shares

A share is a folder the hub serves on `phux-share/1`. Share keys and
full-join satellites both dial that ALPN. The hub reads the live registry
on every request.

```sh
phux host ticket --share-only notes/docs --access rw
phux host join --share-only -
phux share pull notes/docs ./docs
phux share push ./docs notes/docs
```

`pull` and `push` dial the share uplink's certificate on `phux-share/1`.
They do not open the owner socket and they do not send `Command::Share`.

A grant on `a` covers `a` itself and `a/...`. It does not cover `A`, `ab`,
or `ab/x`. An empty prefix covers the whole folder. That is
`SharePath::covers`: the prefix itself is inside the grant.

`pull` checks every name the hub returns before joining it onto the
destination. `../x` and an absolute name are refused on the client. A push
that finds a newer revision writes `name (conflict <time> <host>).ext`
beside the file instead of replacing it.

`read`, `write`, `edit`, `grep`, and `changes` over the share channel check
the grant first. The folder store, edit/grep, and the changes feed are not
in this build: an authorized call returns `not_yet_available` (S04, S05, and
S06). It does not report success. A path outside the grant, or a write on a
read-only grant, is `forbidden`.

A `[share]` table lists the folders. `enabled` defaults to on;
`enabled = false` refuses the share channel and lists nothing. Each
`[[share.entries]]` folder needs a `name` and a `path`, and is read-write
for every machine whose satellite entry says `link = "full"`, unless
`joined` or `exclude` says otherwise. That is not owner access. A share
key implies nothing else.

`[[share]]` is deprecated in favour of `[share]` plus `[[share.entries]]`
with a required `path`. A v0.174.0 file still loads: each old entry keeps
`joined` and `exclude`, gets an empty `path`, and `phux config check`
warns. Rune 0.1.71 through 0.1.74 refuse settings edits once a config has
a `[share]` table, so update Rune after this release.
