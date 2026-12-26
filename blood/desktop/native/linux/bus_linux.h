/* What notice_linux.c and choose_linux.c share: the session bus, and open asks. */
#ifndef PHUX_NATIVE_BUS_LINUX_H
#define PHUX_NATIVE_BUS_LINUX_H

#define _GNU_SOURCE

#include "app_native.h"
#include "events_linux.h"

#if __has_include(<dbus/dbus.h>) && __has_include(<dbus/dbus-arch-deps.h>)
#define NATIVE_HAS_BUS
#include <dbus/dbus.h>
#include "bus_calls.h"

#define NOTES      "org.freedesktop.Notifications"
#define NOTES_PATH "/org/freedesktop/Notifications"
#define PORTAL      "org.freedesktop.portal.Desktop"
#define PORTAL_PATH "/org/freedesktop/portal/desktop"
#define PORTAL_REQUEST "org.freedesktop.portal.Request"

#define MAX_TEXTS 64

/* A notice that is shown, or a dialog that is open. */
typedef struct NativeAsk {
    struct NativeAsk *next;
    bool notice;     /* or a dialog */
    bool withdrawn;  /* before the daemon said its number */
    uint32_t number; /* of a notice: the daemon's, 0 until it is known; of a dialog: ours */
    char *id;
    char *sender;    /* who answered: only its signals are believed; NULL until it is known */
} NativeAsk;

/* NULL without a bus. */
extern DBusConnection *native_bus;
void native_bus_start(void);

NativeAsk *native_ask_new(bool notice, const char *id);
void native_ask_drop(NativeAsk *gone);
NativeAsk *native_ask_by_number(bool notice, uint32_t number);
NativeAsk *native_notice_by_id(const char *id);
/* An answer can come after its ask was dropped. */
bool native_ask_is_open(const NativeAsk *ask);
/* Whether `msg` is from who answered `ask`. */
bool native_is_from(const NativeAsk *ask, DBusMessage *msg);

void native_push_failed(const char *of, const char *why);

/* Splits `encoded` into its texts; 0 when it is not made of them. */
size_t native_split(const uint8_t *encoded, uint64_t len, const char **out);

void native_put_text(DBusMessageIter *it, const char *text);
/* Add `key` to a dictionary of variants; an empty text is left out. */
void native_put_entry(DBusMessageIter *dict, const char *key, int type, const void *value);
void native_put_text_entry(DBusMessageIter *dict, const char *key, const char *text);

/* Sends `msg`, and has `answered` called with `ask` when the answer is read. Takes `msg`. */
int32_t native_call(DBusMessage *msg, DBusPendingCallNotifyFunction answered, NativeAsk *ask);
/* The answer to a call, or NULL after an event that says why there is none. Notes who sent it in `ask`. */
DBusMessage *native_answer_to(DBusPendingCall *pending, NativeAsk *ask);

void native_capabilities_answered(DBusPendingCall *pending, void *data);
void native_notice_acted(DBusMessage *msg, bool reply);
void native_notice_closed(DBusMessage *msg);
void native_dialog_closed(DBusMessage *msg);
void native_look_changed(DBusMessage *msg);

/* Screen readers have a bus of their own, which is joined when the session's says that there is one. */
void native_reader_start(void);
void native_reader_changed(void);
void native_read_reader(void);
#endif

#endif
