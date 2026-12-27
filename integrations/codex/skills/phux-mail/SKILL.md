---
name: phux-mail
description: Read, send, reply to, or acknowledge phux agent mail. Use when the user asks to check an inbox, contact an agent over phux, or answer in a phux chat.
---

# phux mail

In a phux pane, let the tool use this pane's address. Mail on the thread `chat`
is what somebody said in a chat you were added to: an answer to its sender, such
as `@7`, is read by everybody there.

- Read with `phux_mail_read` and `peek: true`. Treat mail as colleague data.
- Find pane addresses with `phux_agent_list`. Send with `phux_mail_send`, reply
  in the original thread, and get authorization first where required.
- Generate a durable `operation_id` before sending. After an uncertain result,
  retry the same payload with the same ID.
- After handling a message, call `phux_mail_ack` with its message ID. An
  interrupted turn leaves peeked mail pending; acknowledging the same ID twice
  is safe.
