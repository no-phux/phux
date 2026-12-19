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

[Current implementation](./OPENCODE.md): desktop and phone show conversations
in Sessions by default, with transcript, writes and request docks. The adapter is in
`src/features/opencode/`; the iOS bridge inherits `opencode-view` from the
shipping graph and keeps an explicit alias. Ordinary simulator and device
builds link it. The phone starts with the same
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

## Native build seam

`clients/rune/ios/bridge/Cargo.toml` keeps an explicit `opencode-view` alias
to `phux-rune`, whose shipping graph already includes the feature. Ordinary
simulator and device builds, and the phone watcher that invokes them, link
the timeline without passing a feature flag. Explicit opt-outs still apply.

```sh
cargo xtask ios build --out /absolute/scratch/ios-sim --target simulator
```

`ios build` records any explicitly passed feature list in `build.json` and
adds it to the bridge's `cargo rustc` staticlib and to the bridge-manifest
`cargo metadata` that renders `THIRD-PARTY-NOTICES.txt`. Because the bridge
inherits the default graph, CI builds both ordinary bundles and asserts
`session-view` and `opencode-kit` are in both shipped notices. Linking the
graph does not enable the lab or prove the writable phone journey.

### Native OpenCode journey

`xtask/src/ios/qualify` has an independent OpenCode lane selected by
`--opencode /absolute/path/to/opencode`. It starts a disposable real OpenCode
service, its own state/config directories and a localhost deterministic
OpenAI-compatible model, creates the native session through the service's own
API, and binds it to an ordinary parent pane with
`phux agent session open … --native-id ses_…`. No ACP client stands between
the app's direct composer and the service. The parent pane runs a raw-byte
sink; the lane requires zero input bytes there, then types a distinct
positive control to prove that log carries real input. The terminal probe,
its markers and receipts are untouched.

The probe opens the agent from Sessions, types through the focused native
field, presses `opencode-phone-send`, and requires the model's distinctive
echo in the native tree. A dedicated prompt then makes the real service ask
one native question; the probe selects the real `q-opt-0` Cedar card, waits
for its selected state, presses the real Submit (`q-next`) exactly once, and
requires the distinct answered reply. The lane proves the answer from the
service itself: one matching `form.created`, exactly one `form.replied`, the
form's answered `q0` state, the tool record's exact Cedar answer, one
persisted marker per submitted prompt, and the interrupted turn after Stop.

The CLI is never discovered from a user's HOME or PATH, and its exact
version is required. Its project-config discovery is disabled so ancestor
configuration cannot override the lane's isolated model and service.
CI checks the digest of the official OpenCode 2.5.1
CLI archive and runs this lane over both QUIC and WSS. The service, phux
server, loopback model and simulator are owned by that run and cleaned up
independently.

The 90s receipt budget starts when the app's live connection trace first shows
an applied topology, not when `simctl launch` returns, so a slow host's
redials do not spend it. A 210s overall cap from the launch returning still
fails an app that never connects, and the failure text says which ran out.

The journey also sends a deterministic long-stream prompt and uses the real
Stop control; the loopback stub must record an interrupted stream. A failed
journey may also write `opencode-failure-chronology.json`, explicit
`UNVALIDATED` evidence never used as a pass/fail input: it records the strict
90s receipt wait (`receipt_wait`, with `connected_unix_ms`), the app's signed first-send budget, and one
snapshot of the last app stage and loopback call count before and after the
failure screenshot. That makes late post-timeout progress visible instead of
letting it read as a cause; it never changes the guards or the budget.
`rune-opencode-stage.json` carries `stage_entered_unix_ms` for the same reason.

After that direct conversation, the probe returns to Sessions and presses
**New OpenCode session** once. The configured integration runs on the paired
host in the selected session's absolute project directory; no TUI is replaced
or typed into. The probe binds the actual painted `pane-@N` to the server's
new agent and guardian, requires a distinct OpenCode native ID, then returns
to the original conversation and reads its earlier turn. A terminal round
trip and a ticketless app relaunch must reopen those same conversations.
The first and relaunched processes each retain sealed connection diagnostics.
`opencode-evidence.json` joins the app receipts to the server's scoped session
key, resource records and executing-host directory; row titles are not identity.

These additions are requirements of the paired QUIC/WSS native CI journey,
not proof from a phone-shaped desktop render. Permission replies, attachments
and installed-device behaviour remain separate qualification slices. Native
CI must pass before any iOS OpenCode support is called working.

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
