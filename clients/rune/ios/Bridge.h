#pragma once
#include <stdbool.h>
#include <stdint.h>
#include <stddef.h>
#include "BloodPhone.h"
#include "ui/mac/ui_abi.h"

// Input strings are UTF-8, NUL-terminated and borrowed for the call only.
// Result strings are owned and freed exactly once with phux_rune_ios_free.
typedef void (*PhuxRuneCallback)(void *context);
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
// Identity calls need no UIKit/Metal and may run on a caller-owned worker.
// identity_create takes context even on failure. The last signer releases
// it, which can happen after identity_destroy if a connection still uses it.
// sign/release must be thread-safe. sign returns DER signature length, or a
// negative result on failure; never write beyond capacity (currently 80).
typedef intptr_t (*PhuxRuneSign)(void *context, const uint8_t *message, size_t length,
                                uint8_t *signature, size_t capacity);
void *phux_rune_ios_identity_create(const uint8_t *point, size_t length, void *context,
                                   PhuxRuneSign sign, PhuxRuneCallback release);
// Never destroy a wrapper during a call borrowing it.
void phux_rune_ios_identity_destroy(void *identity);
// The way to a paired computer as one end of a socket: a descriptor that the
// caller owns and that ends the dial or the connection when it is closed, or
// -1 when the configuration is refused (read phux_rune_ios_error). Validates
// the configuration and clones the optional signer.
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
// Read an error synchronously on the SAME OS THREAD as the failing call,
// before another bridge call or Swift actor/task hop. The slot is thread-local.
char *phux_rune_ios_error(void);
void phux_rune_ios_free(char *text);
