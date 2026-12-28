#pragma once
#include <stdbool.h>
#include <stdint.h>
#include <stddef.h>
#include "BloodPhone.h"

// All host calls are on the UIKit main thread. The CAMetalLayer must outlive
// the host. Strings are UTF-8, NUL-terminated and borrowed for the call only.
// Result strings are owned and freed exactly once with phux_rune_ios_free.
// create takes ownership of context even on failure: release is called when
// the last runtime waker retires. wake/release may run on a worker thread.
typedef void (*PhuxRuneCallback)(void *context);
// Warm the shared GPU device and renderer off the main thread; idempotent.
void phux_rune_ios_prewarm(void);
// Simulator qualification only. Creates a new private, payload-free JSONL trace;
// refuses an existing subscriber/file. Ordinary/device launches never call it.
bool phux_rune_ios_capture_connection_diagnostics(const char *path);
// Final qualification background callback only. Seals capture and exclusively
// publishes its completion/loss receipt before the collector terminates the app.
bool phux_rune_ios_finish_connection_diagnostics(void);
char *phux_rune_ios_validate(const char *configuration);
// Parse a complete pairing link. Secrets remain transient; the result is
// staged for explicit peer confirmation, not saved or dialed by this call.
char *phux_rune_ios_pairing_import(const char *link);
void *phux_rune_ios_create(void *layer, double width, double height, double scale,
                          bool dark, const char *configuration, void *context,
                          PhuxRuneCallback wake, PhuxRuneCallback release, void *identity);
// Identity calls need no UIKit/Metal and may run on a caller-owned worker.
// create takes context even on failure. It retains the immutable signer until
// its last Arc retires (which can be after identity_destroy or host_destroy).
// sign/release must be thread-safe. sign returns DER signature length, or a
// negative result on failure; never write beyond capacity (currently 80).
typedef intptr_t (*PhuxRuneSign)(void *context, const uint8_t *message, size_t length,
                                uint8_t *signature, size_t capacity);
void *phux_rune_ios_identity_create(const uint8_t *point, size_t length, void *context,
                                   PhuxRuneSign sign, PhuxRuneCallback release);
// Callers must not destroy a wrapper during a call borrowing it. Host creation
// clones its signer; the wrapper may then be destroyed independently.
void phux_rune_ios_identity_destroy(void *identity);
// Blood transport. Serialize calls per handle. Open validates configuration,
// clones the optional signer and starts dialing. NULL means validation/start
// failed. Blood owns the protocol handshake and reconnects.
void *phux_blood_way_open(const char *configuration, void *identity);
// Copies exactly one frame including its 4-byte big-endian length prefix.
// May queue before connected. 1 accepted, 0 full (retry), -1 closed/invalid.
int32_t phux_blood_way_send(void *way, const uint8_t *data, size_t length);
// Nonblocking: 0 idle, -2 connected once, -1 temporary failure, -3 permanent
// refusal or malformed frame. Read phux_rune_ios_error for -1 and -3.
// Positive: frame size including prefix; *data borrowed until next poll/close.
intptr_t phux_blood_way_poll(void *way, const uint8_t **data);
// Cancel dial or I/O without waiting. Consume the handle once.
void phux_blood_way_close(void *way);
// The same as one end of a socket: a descriptor that the caller owns and that
// ends the dial or the connection when it is closed, or -1 as for open.
// First comes one line: empty once connected, or "refused WHY" or "lost WHY".
// Then whole frames go both ways, and the end of the stream ends them.
int32_t phux_blood_way_pipe(const char *configuration, void *identity);
char *phux_rune_ios_identity_validate(const char *configuration, void *identity);
char *phux_rune_ios_enrollment_validate(const char *configuration);
// BLOCKING: call off the main thread. Returns owned JSON {"chain_pem":...}.
// A one-use ticket is borrowed for this call only and never stored or logged.
char *phux_rune_ios_enroll(const char *configuration, const char *ticket, void *identity);
// Returns owned JSON {"code":"123456"}: the code `phux pair --confirm` shows for
// this ticket and key (docs/remote.md#confirming-a-pairing). No network.
char *phux_rune_ios_pairing_code(const char *ticket, void *identity);
void phux_rune_ios_destroy(void *host);
void phux_rune_ios_resize(void *host, double width, double height, double scale);
// Report the display's maximum refresh rate in Hz (e.g. 120 Hz on ProMotion).
void phux_rune_ios_display_hz(double hz);
char *phux_rune_ios_frame(void *host);
// Like phux_rune_ios_frame, evaluating animations/scroll physics at now + lead_secs
// (e.g. CADisplayLink.targetTimestamp - CACurrentMediaTime()).
char *phux_rune_ios_frame_at(void *host, double lead_secs);
char *phux_rune_ios_input(void *host, const char *operation);
void phux_rune_ios_touch(void *host, uint64_t identity, uint32_t phase,
                         double x, double y, double seconds);
// True when Rune queued the native control's press for its next frame.
// Queue acceptance is not handler execution or delivery.
bool phux_rune_ios_press(void *host, const char *id);
// A reader's verb for the tree node keyed `key` (phux_rune_ios_tree): click,
// focus, increment, decrement, expand, collapse, context-menu, scroll-up/down/
// left/right, scroll-into-view or custom:<customActions id>; or, with any key,
// escape, page-forward or page-back. True when Rune queued or did it; false
// lets the host fall back to a touch at the element.
bool phux_rune_ios_accessibility_action(void *host, const char *key, const char *verb);
// Answer only this exact frame menu request, original source and offered verb.
bool phux_rune_ios_menu_pick(void *host, uint64_t request, const char *id);
// Visual dismissal is not selection cancellation: a correlated action may follow.
void phux_rune_ios_menu_dismiss(void *host, uint64_t request);
// A tapped card, widget or Dynamic Island: `phux://inbox` or
// `phux://pane/@N`. False when the link is neither.
bool phux_rune_ios_open_link(void *host, const char *url);
// Words the Action Button heard for session `session`: sent to its
// terminal once that session shows, never to another.
void phux_rune_ios_dictate(void *host, const char *session, const char *words);
// Talk to Phux: JSON {words, session?, host?, folder?}. A session gets the
// words as dictation; otherwise Claude Code starts on them in a new session.
void phux_rune_ios_talk(void *host, const char *request);
// The sheet's menus as JSON {host, hosts: [{name, here, folders}], sessions}.
char *phux_rune_ios_talk_menu(void *host);
// Make `name` the host Talk to Phux starts agents on.
void phux_rune_ios_set_talk_host(void *host, const char *name);
// Where the phone's Live Activity gateway takes agent counts, and its grant
// there: written to every computer it attaches to.
void phux_rune_ios_set_live(void *host, const char *device, const char *gateway, const char *grant);
// Answers a frame's `paste` request with the system pasteboard's text.
void phux_rune_ios_paste(void *host, const char *text);
// One picked file for a frame's `attaching` request, borrowed for this call.
// Null data: it could not be read, which is said rather than dropped.
void phux_rune_ios_attach(void *host, uint64_t id, const char *extension,
                          const uint8_t *data, size_t length);
// The system keyboard's overlap of the surface, in points: where it settles
// and where it is drawn this frame. The layout takes the settled edge at
// once; the key bar, composer and notices ride the drawn one.
void phux_rune_ios_keyboard(void *host, double target, double presented);
// The app is coming back from the background: start the link back now.
void phux_rune_ios_foreground(void *host);
// The network path changed: rebind the connection and probe it now.
void phux_rune_ios_path_changed(void *host);
// A pinch over the terminal: phase 0 began, 1 changed, 2 ended, 3 cancelled;
// scale since it began, at view point (x, y) where it began. The text
// follows it live and its size steps once as it ends.
void phux_rune_ios_pinch(void *host, uint32_t phase, double scale, double x, double y);
void phux_rune_ios_active(void *host, bool active);
// The system's appearance and accessibility settings. bold_text is iOS
// Bold Text. content_size is a UIContentSizeCategory raw value; an unknown
// one reads as the default. assistive: VoiceOver or Switch Control runs, so
// the terminal's screen is built as words for it.
void phux_rune_ios_traits(void *host, bool dark, bool reduced_motion, bool increased_contrast,
                          bool reduce_transparency, bool bold_text, const char *content_size,
                          bool assistive);
// A pointer's secondary click at view point (x, y): true when Rune offers
// Paste there (the next frame's `paste_menu`); false leaves it a touch.
bool phux_rune_ios_secondary_click(void *host, double x, double y);
// A trackpad's or wheel's scroll at view point (x, y): dx, dy points since
// the last call. phase: 0 began, 1 moved, 2 ended or cancelled.
void phux_rune_ios_scroll(void *host, uint32_t phase, double dx, double dy, double x, double y);
// Whether a hardware keyboard is attached: the key bar stays down.
void phux_rune_ios_hardware_keyboard(void *host, bool attached);
// Qualification log: the probe observed input_ready and is about to type.
void phux_rune_ios_trace_input_ready(void *host);
char *phux_rune_ios_report(void *host, const char *marker);
char *phux_rune_ios_tree(void *host);
// Read an error synchronously on the SAME OS THREAD as the failing call,
// before another bridge call or Swift actor/task hop. The slot is thread-local.
char *phux_rune_ios_error(void);
void phux_rune_ios_free(char *text);
