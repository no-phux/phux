/* The session bus and what comes from it. Nothing waits for an answer: answers are read when the app polls.
 * See ../app_native.h. */
#include "bus_linux.h"

#ifdef NATIVE_HAS_BUS
#include <stdlib.h>
#include <string.h>

void native_push_failed(const char *of, const char *why) {
    native_push_event('f', (const char *[]){ of, why }, 2);
}

/* ---- What has been asked and not answered ---- */

DBusConnection *native_bus = NULL;
static NativeAsk *g_asks = NULL;

NativeAsk *native_ask_new(bool notice, const char *id) {
    NativeAsk *a = calloc(1, sizeof *a);
    if (a == NULL) return NULL;
    *a = (NativeAsk){ .next = g_asks, .notice = notice, .id = strdup(id) };
    if (a->id == NULL) {
        free(a);
        return NULL;
    }
    g_asks = a;
    return a;
}

void native_ask_drop(NativeAsk *gone) {
    NativeAsk **at = &g_asks;
    while (*at != NULL && *at != gone) at = &(*at)->next;
    if (*at == NULL) return;
    *at = gone->next;
    free(gone->id);
    free(gone->sender);
    free(gone);
}

NativeAsk *native_ask_by_number(bool notice, uint32_t number) {
    NativeAsk *a = g_asks;
    while (a != NULL && (a->notice != notice || a->number != number)) a = a->next;
    return number == 0 ? NULL : a;
}

NativeAsk *native_notice_by_id(const char *id) {
    NativeAsk *a = g_asks;
    while (a != NULL && (!a->notice || a->withdrawn || strcmp(a->id, id) != 0)) a = a->next;
    return a;
}

bool native_ask_is_open(const NativeAsk *ask) {
    const NativeAsk *a = g_asks;
    while (a != NULL && a != ask) a = a->next;
    return a != NULL;
}

/* ---- Messages ---- */

size_t native_split(const uint8_t *encoded, uint64_t len, const char **out) {
    if (encoded == NULL || len == 0 || len > NATIVE_MAX_INPUT_BYTES || encoded[len - 1] != 0) return 0;
    size_t n = 0;
    for (const char *at = (const char *)encoded, *end = at + len; at < end; at += strlen(at) + 1) {
        if (n == MAX_TEXTS || !dbus_validate_utf8(at, NULL)) return 0;
        out[n++] = at;
    }
    return n;
}

void native_put_text(DBusMessageIter *it, const char *text) {
    dbus_message_iter_append_basic(it, DBUS_TYPE_STRING, &text);
}

void native_put_entry(DBusMessageIter *dict, const char *key, int type, const void *value) {
    DBusMessageIter entry, variant;
    const char sig[] = { (char)type, 0 };
    dbus_message_iter_open_container(dict, DBUS_TYPE_DICT_ENTRY, NULL, &entry);
    native_put_text(&entry, key);
    dbus_message_iter_open_container(&entry, DBUS_TYPE_VARIANT, sig, &variant);
    dbus_message_iter_append_basic(&variant, type, value);
    dbus_message_iter_close_container(&entry, &variant);
    dbus_message_iter_close_container(dict, &entry);
}

void native_put_text_entry(DBusMessageIter *dict, const char *key, const char *text) {
    if (text[0] != 0) native_put_entry(dict, key, DBUS_TYPE_STRING, &text);
}

int32_t native_call(DBusMessage *msg, DBusPendingCallNotifyFunction answered, NativeAsk *ask) {
    DBusPendingCall *pending = NULL;
    bool sent = dbus_connection_send_with_reply(native_bus, msg, &pending, DBUS_TIMEOUT_USE_DEFAULT) && pending != NULL;
    dbus_message_unref(msg);
    if (!sent) {
        if (ask != NULL) native_ask_drop(ask);
        return NATIVE_ERR_FAILED;
    }
    dbus_pending_call_set_notify(pending, answered, ask, NULL);
    dbus_pending_call_unref(pending);
    dbus_connection_flush(native_bus);
    return NATIVE_OK;
}

DBusMessage *native_answer_to(DBusPendingCall *pending, NativeAsk *ask) {
    DBusMessage *msg = dbus_pending_call_steal_reply(pending);
    if (msg == NULL) return NULL;
    if (dbus_message_get_type(msg) != DBUS_MESSAGE_TYPE_ERROR) {
        const char *sender = dbus_message_get_sender(msg);
        if (ask != NULL && ask->sender == NULL && sender != NULL) ask->sender = strdup(sender);
        return msg;
    }
    const char *why = NULL;
    if (!dbus_message_get_args(msg, NULL, DBUS_TYPE_STRING, &why, DBUS_TYPE_INVALID)) why = dbus_message_get_error_name(msg);
    if (ask != NULL) native_push_failed(ask->id, why);
    dbus_message_unref(msg);
    return NULL;
}

/* ---- The bus ---- */

static DBusHandlerResult on_message(DBusConnection *bus, DBusMessage *msg, void *data) {
    (void)bus; (void)data;
    if (dbus_message_is_signal(msg, NOTES, "ActionInvoked")) native_notice_acted(msg, false);
    else if (dbus_message_is_signal(msg, NOTES, "NotificationReplied")) native_notice_acted(msg, true);
    else if (dbus_message_is_signal(msg, NOTES, "NotificationClosed")) native_notice_closed(msg);
    else if (dbus_message_is_signal(msg, PORTAL_REQUEST, "Response")) native_dialog_closed(msg);
    else if (dbus_message_is_signal(msg, "org.freedesktop.portal.Settings", "SettingChanged")) native_look_changed(msg);
    else if (dbus_message_is_signal(msg, "org.freedesktop.DBus.Properties", "PropertiesChanged")) native_reader_changed();
    else if (dbus_message_is_signal(msg, "org.freedesktop.DBus", "NameOwnerChanged")) native_reader_changed();
    return DBUS_HANDLER_RESULT_NOT_YET_HANDLED;
}

void native_bus_start(void) {
    if (native_bus != NULL || !native_bus_load()) return;
    DBusConnection *bus = dbus_bus_get_private(DBUS_BUS_SESSION, NULL);
    if (bus == NULL) return;
    dbus_connection_set_exit_on_disconnect(bus, FALSE);
    int fd = -1;
    if (!dbus_connection_add_filter(bus, on_message, NULL, NULL) || !dbus_connection_get_unix_fd(bus, &fd)) {
        dbus_connection_close(bus);
        dbus_connection_unref(bus);
        return;
    }
    native_bus = bus;
    native_watch(fd);
    dbus_bus_add_match(bus, "type='signal',sender='" NOTES "',interface='" NOTES "'", NULL);
    dbus_bus_add_match(bus, "type='signal',sender='" PORTAL "',interface='" PORTAL_REQUEST "',member='Response'", NULL);
    DBusMessage *msg = dbus_message_new_method_call(NOTES, NOTES_PATH, NOTES, "GetCapabilities");
    if (msg != NULL) (void)native_call(msg, native_capabilities_answered, NULL);
    native_reader_start();
}

/* Another program on the bus must not press a button for the person. */
bool native_is_from(const NativeAsk *ask, DBusMessage *msg) {
    return ask != NULL && ask->sender != NULL && dbus_message_has_sender(msg, ask->sender);
}

/* A bus that has ended stays readable: it is let go, and the app goes on without. */
void native_read_bus(void) {
    native_read_reader();
    if (native_bus == NULL) return;
    bool lives = dbus_connection_read_write(native_bus, 0);
    while (dbus_connection_dispatch(native_bus) == DBUS_DISPATCH_DATA_REMAINS) {}
    if (lives) return;
    dbus_connection_close(native_bus);
    dbus_connection_unref(native_bus);
    native_bus = NULL;
}

#else

int32_t phux_native_notice_post(const uint8_t *encoded, uint64_t len) { (void)encoded; (void)len; return NATIVE_ERR_UNSUPPORTED; }
int32_t phux_native_notice_withdraw(const uint8_t *id, uint64_t len) { (void)id; (void)len; return NATIVE_ERR_UNSUPPORTED; }
int32_t phux_native_choose(const uint8_t *encoded, uint64_t len) { (void)encoded; (void)len; return NATIVE_ERR_UNSUPPORTED; }

#endif
