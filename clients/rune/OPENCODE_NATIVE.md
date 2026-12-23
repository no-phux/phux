# Native OpenCode sessions in Phux

Read a live turn, send or stop a prompt, or answer a request from desktop
or a paired iPhone. The agent keeps running on its original host as you
switch devices.

```text
desktop / phone Rune window (one Desk, different stage + input host)
  └─ Phux: AgentSession topology, native ID, parent, endpoint lease, forward
       └─ OpenCode service on the host: history, stream, prompt receipts, tools
            └─ upstream session-view + opencode-kit + opencode-pickers
```

## Start with what works

| Owner | Existing interface | Use it for |
| --- | --- | --- |
| Phux | `AgentSession` topology, native ID, parent resource; `AGENT_SESSION_ENDPOINT` | Discover/address sessions, authorize access, reach the host through its forward; owns resource selection, split layout and terminal fallback. |
| OpenCode service | Session history, streaming, prompt receipts, tool requests | Authority for the conversation; runs the agent on the host in its project. |
| [OpenCode desktop](https://github.com/anomalyco/opencode/tree/dev/packages/desktop) | `session-view`, `opencode-kit`, `opencode-pickers` | Embed timeline, composer, pickers and request widgets. Do not embed the app shell or run the service on the phone. |
| Rune / iOS | `Desk`, native `LayerHost`, target-bound `UITextInput` bridge | Reuse the adapter and phone stage; UIKit owns keyboard, safe areas and accessibility; shared Phux text input edits. |

[Current implementation](./OPENCODE.md): desktop and phone show conversations
in Sessions by default with transcript, writes and docks. The adapter is in
`src/features/opencode/`; the iOS bridge inherits `opencode-view` from the
shipping graph and keeps an alias, so simulator/device builds link it. Phone
starts the same `Desk` with a different stage and input host;
`src/desk/native_input/target.rs` admits only known focused field owners, so
the feature alone cannot make its keyboard a composer.

Reuse the existing endpoint route first. Its credential is service-wide, not a
transcript grant: even a read-only *UI* must not relax joint parent-pane and
server `INPUT` checks. Honor disabled forwarding and unsupported servers; keep
credentials memory-only; retire endpoint/transcript/pending input on view or
connection change. Scope by Phux connection/host, resource and upstream
identity; a matching native ID alone must not cross machines. See [endpoint
security](../../docs/security.md#agent-provider-endpoints). Do not add a wire
protocol, provider abstraction, second transcript store or phone local service
discovery without a demonstrated limitation.

## Milestones in order

Each is a gate closed by real app evidence, not a compiling patch or
phone-shaped desktop capture.

1. **Open and follow an existing session.** From Sessions open an eligible
   OpenCode resource with the same transcript and connection state as desktop;
   keep the original shell reachable, and give missing/refused/stale/unsupported
   sessions a clear next action. Prove the iOS framework feature and dependency
   graph in native CI and a paired simulator following a live turn. The
   writable phone path uses the same native input route, not a read-only
   preview substitute.
2. **Continue the turn.** Give the focused phone session the upstream composer,
   Send/Stop and dock. Bind native input to the current writable resource and
   invalidate old tokens on selection, app/connection transitions and request
   takeover. Keep drafts on refusal/uncertain delivery, never auto-replay or
   send terminal bytes. Keep ACP's Inbox the single answer route when it owns a
   request. Test UIKit editing/composition at small widths and both keyboard
   types; attachments and pickers are separate slices.
3. **Make it a normal Phux resource.** Launch/resume from desktop palette or
   phone Sessions without a shell command, with real host/project selection and
   existing launch/attach contracts. Continue the turn across devices, keep
   agents beside terminal work, and make “needs attention” lead to the right
   resource. Require restart/reconnect and mixed-pane regressions before
   lifting lab/packaging gates. A provider-picker redesign or mobile service
   is not a prerequisite.

Update OpenCode and its Rune pin together and verify the improvement in the
app.

## Native build seam

`clients/rune/ios/bridge/Cargo.toml` keeps an explicit `opencode-view` alias to
`phux-rune`, whose shipping graph already has the feature. Ordinary simulator
and device builds, and the phone watcher, link the timeline without a feature
flag; explicit opt-outs still apply.

```sh
cargo xtask ios build --out /absolute/scratch/ios-sim --target simulator
```

`ios build` records any explicit feature list in `build.json` and adds it to
the bridge's `cargo rustc` staticlib and notice `cargo metadata`. Because the
bridge inherits the default graph, CI builds both ordinary bundles and asserts
`session-view` and `opencode-kit` appear in both shipped notices. Linking does
not enable the lab or prove the writable phone journey.

### Native OpenCode journey

`xtask/src/ios/qualify` has an OpenCode lane selected by
`--opencode /absolute/path/to/opencode`. It starts a disposable real service
with state/config dirs and a localhost deterministic OpenAI-compatible model,
creates the native session through the service API, and binds it to an
ordinary parent pane with `phux agent session open … --native-id ses_…`. No
ACP sits between app composer and service. The parent runs a raw-byte sink:
zero input bytes are required there, then a distinct positive control proves
the log carries real input; terminal probe markers/receipts stay untouched.

The probe opens the agent from Sessions, types through the focused native
field, presses `opencode-phone-send`, and requires the model echo in the native
tree. A dedicated prompt makes the service ask one multi-select question; the
probe selects `q-opt-0` Cedar, waits for selected state, presses Send (`q-next`)
once, and requires the distinct reply. The lane proves the answer from the
service: one `form.created`, one `form.replied`, answered `q0`, the tool
record's exact Cedar answer, one persisted marker per prompt, and the
interrupted turn after Stop.

The CLI is never discovered via `HOME`/`PATH`; its exact version is required
and project-config discovery is disabled so ancestors cannot override the
isolated model/service. CI checks the official OpenCode 2.5.1 CLI archive
digest and runs this lane over QUIC and WSS. Service, phux server, loopback
model and simulator are owned and cleaned up by that run.

The 90 s receipt budget starts when the app's live trace first shows an applied
topology (not at `simctl launch`), so slow-host redials don't spend it; a 210 s
cap from launch return still fails an app that never connects, and failure text
names which ran out.

The journey also sends a deterministic long-stream prompt and uses Stop; the
stub must record an interrupted stream. A failed journey may write
`opencode-failure-chronology.json`, explicit `UNVALIDATED` evidence never used
for pass/fail: the strict 90 s receipt wait (`receipt_wait`, with
`connected_unix_ms`), the signed first-send budget, and one stage/loopback-call
snapshot before and after the failure screenshot. That explains late progress
without changing guards or budget; `rune-opencode-stage.json` carries
`stage_entered_unix_ms` for the same reason.

Then the probe returns to Sessions and presses **New OpenCode session** once.
The configured integration runs on the paired host in the selected session's
absolute directory; no TUI is replaced or typed into. The probe binds the
painted `pane-@N` to the new agent/guardian, requires a distinct OpenCode
native ID, returns to the original conversation and reads its earlier turn. A
terminal round trip and ticketless app relaunch reopen those conversations;
both processes retain sealed connection diagnostics. `opencode-evidence.json`
joins app receipts to the server's scoped session key, resource records and
executing-host directory; titles are not identity.

These are requirements of the paired QUIC/WSS native CI journey, not proof
from a phone-shaped desktop render. Permission replies, attachments and
installed-device behaviour remain separate slices. Native CI must pass before
iOS OpenCode support is called working.

## What counts as done

- Real OpenCode session, isolated Phux server, same host/project/session on
  desktop and paired iOS. Prove live updates and reconnect, then send, stop and
  answer exactly once when in scope. Cover refused authority, unrelated
  provider, focus/host change and an ordinary terminal pane on the same server.
  Exercise iOS on QUIC and WSS in the native lane; desktop captures do not count.
- Inspect before/after whole frames at 1100×720 and 393×852, including light,
  dark, 2×, keyboard-constrained and accessible states as applicable: loading,
  live transcript, and the honest failure with shell fallback. Follow [Visual
  review](./VISUAL_REVIEW.md). Use a separate reviewer per slice, record the
  verdict, and re-review after fixes.
- Run affected [Rune gates](./DEVELOP.md) and require genuine Ready CI and
  native receipts. Report fixture, isolated live-server, paired simulator and
  installed-device evidence separately. The follower uses native CI for iOS
  builds/simulator qualification; the phone watcher alone builds, signs,
  publishes and manages the device.
