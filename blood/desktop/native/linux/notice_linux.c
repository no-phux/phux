/* Notifications (org.freedesktop.Notifications). See ../app_native.h. */
#include "bus_linux.h"

#ifdef NATIVE_HAS_BUS
#include <stdlib.h>
#include <string.h>

static bool g_can_reply = false;

static void close_notice(uint32_t number) {
    DBusMessage *msg = dbus_message_new_method_call(NOTES, NOTES_PATH, NOTES, "CloseNotification");
    if (msg == NULL) return;
    dbus_message_append_args(msg, DBUS_TYPE_UINT32, &number, DBUS_TYPE_INVALID);
    dbus_message_set_no_reply(msg, TRUE);
    dbus_connection_send(native_bus, msg, NULL);
    dbus_message_unref(msg);
    dbus_connection_flush(native_bus);
}

void native_capabilities_answered(DBusPendingCall *pending, void *data) {
    (void)data;
    DBusMessage *msg = native_answer_to(pending, NULL);
    if (msg == NULL) return;
    char **names = NULL;
    int n = 0;
    if (dbus_message_get_args(msg, NULL, DBUS_TYPE_ARRAY, DBUS_TYPE_STRING, &names, &n, DBUS_TYPE_INVALID)) {
        for (int i = 0; i < n; i++) if (strcmp(names[i], "inline-reply") == 0) g_can_reply = true;
        dbus_free_string_array(names);
    }
    dbus_message_unref(msg);
}

static void notice_answered(DBusPendingCall *pending, void *data) {
    NativeAsk *a = data;
    if (!native_ask_is_open(a)) return;
    DBusMessage *msg = native_answer_to(pending, a);
    dbus_uint32_t number = 0;
    if (msg != NULL) {
        dbus_message_get_args(msg, NULL, DBUS_TYPE_UINT32, &number, DBUS_TYPE_INVALID);
        dbus_message_unref(msg);
    }
    a->number = number;
    if (number != 0 && a->withdrawn) close_notice(number);
    if (number == 0 || a->withdrawn) native_ask_drop(a);
}

/* A daemon reads the body as markup. */
static char *escaped(const char *text) {
    char *out = malloc(strlen(text) * 5 + 1);
    if (out == NULL) return NULL;
    char *at = out;
    for (; *text != 0; text++) {
        if (*text == '&') at = stpcpy(at, "&amp;");
        else if (*text == '<') at = stpcpy(at, "&lt;");
        else if (*text == '>') at = stpcpy(at, "&gt;");
        else *at++ = *text;
    }
    *at = 0;
    return out;
}

static void put_actions(DBusMessageIter *it, const char *const *texts, size_t n) {
    DBusMessageIter list;
    dbus_message_iter_open_container(it, DBUS_TYPE_ARRAY, "s", &list);
    native_put_text(&list, "default");
    native_put_text(&list, "Open");
    if (g_can_reply && texts[4][0] != 0) {
        native_put_text(&list, "inline-reply");
        native_put_text(&list, texts[4]);
    }
    for (size_t i = 5; i < n; i++) native_put_text(&list, texts[i]);
    dbus_message_iter_close_container(it, &list);
}

static void put_hints(DBusMessageIter *it, const char *sound) {
    DBusMessageIter dict;
    dbus_message_iter_open_container(it, DBUS_TYPE_ARRAY, "{sv}", &dict);
    native_put_text_entry(&dict, "desktop-entry", "sh.phux.blood");
    if (strcmp(sound, "default") == 0) sound = "message-new-instant";
    native_put_text_entry(&dict, strchr(sound, '/') != NULL ? "sound-file" : "sound-name", sound);
    dbus_message_iter_close_container(it, &dict);
}

int32_t phux_native_notice_post(const uint8_t *encoded, uint64_t len) {
    const char *f[MAX_TEXTS];
    if (native_bus == NULL) return NATIVE_ERR_UNSUPPORTED;
    size_t n = native_split(encoded, len, f);
    if (n < 5 || n % 2 == 0) return NATIVE_ERR_INVALID_ARG;
    NativeAsk *old = native_notice_by_id(f[0]);
    dbus_uint32_t replaces = old != NULL ? old->number : 0;
    /* One without a number yet is closed when it gets it. */
    if (old != NULL && replaces == 0) old->withdrawn = true;
    DBusMessage *msg = dbus_message_new_method_call(NOTES, NOTES_PATH, NOTES, "Notify");
    char *body = escaped(f[2]);
    NativeAsk *a = msg != NULL && body != NULL ? native_ask_new(true, f[0]) : NULL;
    if (a == NULL) {
        if (msg != NULL) dbus_message_unref(msg);
        free(body);
        return NATIVE_ERR_FAILED;
    }
    if (replaces != 0) {
        a->number = replaces;
        a->sender = old->sender;
        old->sender = NULL;
        native_ask_drop(old);
    }
    DBusMessageIter it;
    dbus_message_iter_init_append(msg, &it);
    native_put_text(&it, "Phux Blood");
    dbus_message_iter_append_basic(&it, DBUS_TYPE_UINT32, &replaces);
    native_put_text(&it, "");
    native_put_text(&it, f[1]);
    native_put_text(&it, body);
    put_actions(&it, f, n);
    put_hints(&it, f[3]);
    dbus_int32_t shown_ms = 30000;
    dbus_message_iter_append_basic(&it, DBUS_TYPE_INT32, &shown_ms);
    free(body);
    return native_call(msg, notice_answered, a);
}

int32_t phux_native_notice_withdraw(const uint8_t *id, uint64_t len) {
    const char *f[MAX_TEXTS];
    if (native_bus == NULL) return NATIVE_ERR_UNSUPPORTED;
    if (native_split(id, len, f) != 1) return NATIVE_ERR_INVALID_ARG;
    NativeAsk *a = native_notice_by_id(f[0]);
    if (a == NULL) return NATIVE_OK;
    if (a->number == 0) {
        a->withdrawn = true;
        return NATIVE_OK;
    }
    close_notice(a->number);
    native_ask_drop(a);
    return NATIVE_OK;
}

void native_notice_acted(DBusMessage *msg, bool reply) {
    dbus_uint32_t number = 0;
    const char *text = "";
    if (!dbus_message_get_args(msg, NULL, DBUS_TYPE_UINT32, &number, DBUS_TYPE_STRING, &text, DBUS_TYPE_INVALID)) return;
    NativeAsk *a = native_ask_by_number(true, number);
    if (!native_is_from(a, msg) || a->withdrawn) return;
    /* A press on the reply button itself comes with the text, as a reply. */
    if (!reply && strcmp(text, "inline-reply") == 0) return;
    const char *button = reply ? "reply" : strcmp(text, "default") == 0 ? "" : text;
    native_push_event('n', (const char *[]){ a->id, button, reply ? text : "" }, 3);
}

void native_notice_closed(DBusMessage *msg) {
    dbus_uint32_t number = 0;
    dbus_uint32_t why = 0;
    if (!dbus_message_get_args(msg, NULL, DBUS_TYPE_UINT32, &number, DBUS_TYPE_UINT32, &why, DBUS_TYPE_INVALID)) return;
    NativeAsk *a = native_ask_by_number(true, number);
    if (native_is_from(a, msg)) native_ask_drop(a);
}

#endif
