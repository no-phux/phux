---
publish: false
---

# Many short-lived things

For a [creator](./creators.md) that makes blocks that end quickly, such as jobs
and tool runs.

phux keeps every `external` you ever used, so that something a person closed
never comes back by itself. A creator can use **16,384** of them. That is about
45 new ones a day for a year. After that a new one is refused, and everything
you announced before still works:

```text
"answer": {"failed": {"why": "it has used 16384 ids of its own; …"}}
```

If you make many things that end quickly:

- **Announce what a person would look for**, such as a conversation. Its steps,
  tool runs and messages are records in its log.
- **Use one `external` for one place that is used again**, such as `worker-3` or
  `nightly-build`. When the job in it ends, send `block_ended`. Announce the
  same `external` for the next job: it gets the same block and a new `run`. If
  a person closed it, it stays closed until a person asks for it.
- **Let phux start it** when a person or an agent in phux asks for it
  (`"opens": true`). Such a block has no `external` and uses none up.

Don't announce something again only to show that it is still there.
