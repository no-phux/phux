# Native OpenCode sessions in Phux

The goal is to open the same OpenCode session on a desktop or paired iPhone,
read the live turn, send or stop a prompt, and answer a request without
typing into a terminal. On desktop it sits naturally alongside shells and
other resources; on phone it is a thumb-friendly session surface, not a small
desktop pane. Switching between devices does not move the agent, migrate its
project or stall its turn. A shell remains one tap away when there is one.

## Start with what works

| Owner | Existing interface | Use it for |
| --- | --- | --- |
| Phux | `AgentSession` topology, its native ID and parent resource; `AGENT_SESSION_ENDPOINT` | Discover and address sessions, authorize access, and reach the connected host through the existing forward. Phux owns resource selection, split layout and the terminal fallback. |
| OpenCode service | Session history, streaming, prompt receipts and tool requests | Remains the authority for the conversation and runs the agent in its project on the host. |
| [`opencode-rune`](https://github.com/anomalyco/opencode-rune) | `session-view` and `opencode-kit` | Embed the actual timeline, composer and request widgets; use the upstream client and transcript model. Do not embed the standalone app shell or run the OpenCode service on the phone. |
| Rune / iOS | Phux's `Desk`, native `LayerHost` and target-bound `UITextInput` bridge | Reuse the desktop feature adapter and phone stage. Let UIKit own native keyboard, safe areas and accessibility; use the shared Phux text-input path for the session editor. |

[Current implementation](./OPENCODE.md): desktop already has an optional lab
including transcript, writes and request docks. Its adapter is in
`src/features/opencode/`; `view.rs` deliberately excludes phone form and the
iOS bridge does not enable `opencode-view`. The phone starts with the same
Desk but a different stage and input host. `src/desk/native_input/target.rs`
admits only known, focused field owners. Enabling the Cargo feature alone
cannot make that host's keyboard a session composer.

Reuse the existing endpoint route first. Its credential is service-wide,
not a transcript-only grant: even a read-only *UI* must not relax the joint
parent-pane and server `INPUT` checks. Honor disabled forwarding and
unsupported servers, keep credentials memory-only, and retire endpoint,
transcript and pending input on the corresponding view or connection change.
Scope by Phux connection/host, resource, and upstream identity; a matching
native ID alone must not let state cross machines. See
[endpoint security](../../docs/security.md#agent-provider-endpoints).
Do not add a new wire protocol, provider abstraction, second transcript
store, or local service discovery on the phone to make the first slice work.
A different transport is warranted only by a demonstrated limitation of
the existing path.

## Milestones in order

1. **Internal checkpoint: open and follow an existing session.** From
   Sessions, open an eligible
   OpenCode resource and see the same transcript and connection state as
   desktop. Start under the existing lab. Keep opening the original shell
   possible; give missing, refused, stale and unsupported sessions a clear
   next action. The phone preview must not expose an editor or permit writes
   until native input ownership has a tested implementation. Prove the iOS
   framework feature and its dependency graph in native CI, and prove a paired
   simulator can follow a live turn. Do not ship read-only as the phone
   experience; carry the checkpoint into the writable flow below.
2. **Continue the turn.** Give the focused phone session the upstream
   composer, explicit Send and Stop, and the correct request dock. Bind
   native input to the current writable resource and invalidate old tokens
   on selection, app/connection transitions and request takeover. Keep the
   draft on refusal or uncertain delivery, never auto-replay, and do not send
   terminal bytes. Keep ACP's existing Inbox the single answer route when it
   owns a request. Test UIKit editing and compose at small widths with both
   keyboard types; attachments and pickers follow once that basic loop works.
3. **Make it a normal Phux resource.** Launch or resume from desktop’s command
   palette and the phone’s Sessions page, without a shell command. Use
   a real host/project selection and existing launch/attach contracts where
   they apply. Continue the same turn across desktop and phone, keep agents
   visible beside terminal work, and make “needs attention” lead to the
   right resource. Require restart/reconnect and mixed pane regressions
   before lifting lab and packaging gates. A provider-picker redesign or
   independent OpenCode service on mobile is not a prerequisite.

Split a milestone at a real user task; do not claim the milestone finished
on a patch that only makes the feature compile. An upstream pin and its
opencode-rune partner move together; a bump must still ship a visible UX
improvement, not become the project by itself.

## What counts as done

- Real OpenCode session, isolated Phux server, same host/project/session
  visible on desktop and paired iOS. Prove live updates and reconnect,
  then send, stop and answer exactly once when those actions are in scope.
  Cover refused authority, unrelated provider, focus/host change and an
  ordinary terminal pane on the same server. Exercise iOS on both QUIC and
  WSS in the existing native qualification lane; phone-shaped desktop
  captures do not count as native proof.
- Inspect before/after whole frames at 1100×720 and 393×852, including light,
  dark, 2×, keyboard-constrained and accessible states as applicable.
  Include loading, a live transcript, and the honest failure with its shell
  fallback. Follow [Visual review](./VISUAL_REVIEW.md). For each slice use a
  separate reviewer, record its verdict, and re-review changes after fixes.
- Run the affected [Rune gates](./DEVELOP.md) and require genuine Ready CI
  and native receipts. Report fixture, isolated live-server, paired
  simulator and installed-device evidence separately. The follower uses
  native CI for iOS builds and simulator qualification. The phone watcher
  alone builds for delivery, signs, publishes and manages the device.
