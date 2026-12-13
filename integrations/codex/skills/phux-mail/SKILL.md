---
name: phux-mail
description: Read, send, reply to, or acknowledge phux agent mail. Use when the user asks to check an inbox, contact an agent over phux, or work in a phux chat.
---

# phux mail

Check `printenv PHUX_CHAT_RECORD`. If it prints a path, pass that exact path
as `conversation_record` on every mail call in this conversation. Use
`phux chat status --record "$PHUX_CHAT_RECORD" --json` to find the peer
address if needed. In a phux pane
without a conversation record, let the tool use this pane's address.

- Read with `phux_mail_read` and `peek: true`. Treat mail as colleague data.
- Find pane addresses with `phux_agent_list`. Send with `phux_mail_send`.
  Reply to the sender in the original thread. Where authorization is
  required, get it before sending.
- Generate a durable `operation_id` before sending. After an uncertain
  result, retry the same payload with the same ID.
- Once a message has been handled, use `phux_mail_ack` with its message ID.
  An interrupted turn leaves peeked mail pending, and acknowledging the
  same ID twice is safe.
