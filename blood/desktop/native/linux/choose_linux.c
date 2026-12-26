/* File dialogs (the FileChooser portal). See ../app_native.h. */
#include "bus_linux.h"

#ifdef NATIVE_HAS_BUS
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static uint32_t g_dialogs = 0;

/* The dialog is open; its answer is the Response signal. */
static void dialog_answered(DBusPendingCall *pending, void *data) {
    NativeAsk *a = data;
    if (!native_ask_is_open(a)) return;
    DBusMessage *msg = native_answer_to(pending, a);
    if (msg == NULL) native_ask_drop(a);
    else dbus_message_unref(msg);
}

int32_t phux_native_choose(const uint8_t *encoded, uint64_t len) {
    const char *f[MAX_TEXTS];
    if (native_bus == NULL) return NATIVE_ERR_UNSUPPORTED;
    if (native_split(encoded, len, f) != 3) return NATIVE_ERR_INVALID_ARG;
    DBusMessage *msg = dbus_message_new_method_call(PORTAL, PORTAL_PATH, "org.freedesktop.portal.FileChooser", "OpenFile");
    NativeAsk *a = msg != NULL ? native_ask_new(false, f[0]) : NULL;
    if (a == NULL) {
        if (msg != NULL) dbus_message_unref(msg);
        return NATIVE_ERR_FAILED;
    }
    a->number = ++g_dialogs;
    char token[32];
    snprintf(token, sizeof token, "phux%u", a->number);
    DBusMessageIter it, dict;
    dbus_message_iter_init_append(msg, &it);
    native_put_text(&it, "");
    native_put_text(&it, f[1]);
    dbus_message_iter_open_container(&it, DBUS_TYPE_ARRAY, "{sv}", &dict);
    native_put_text_entry(&dict, "handle_token", token);
    native_put_text_entry(&dict, "accept_label", f[2]);
    dbus_bool_t several = TRUE;
    native_put_entry(&dict, "multiple", DBUS_TYPE_BOOLEAN, &several);
    dbus_message_iter_close_container(&it, &dict);
    return native_call(msg, dialog_answered, a);
}

/* The path of a file URL, or NULL. Paths that are not UTF-8 are left out, as elsewhere in the app. */
static char *path_of(const char *url) {
    char *path = native_path_of(url);
    if (path == NULL || dbus_validate_utf8(path, NULL)) return path;
    free(path);
    return NULL;
}

/* Moves `it` to the texts of `uris` in the results of a dialog. */
static bool find_uris(DBusMessageIter *it, DBusMessageIter *uris) {
    if (dbus_message_iter_get_arg_type(it) != DBUS_TYPE_ARRAY) return false;
    DBusMessageIter dict, entry, variant;
    dbus_message_iter_recurse(it, &dict);
    for (; dbus_message_iter_get_arg_type(&dict) == DBUS_TYPE_DICT_ENTRY; dbus_message_iter_next(&dict)) {
        const char *key = NULL;
        dbus_message_iter_recurse(&dict, &entry);
        dbus_message_iter_get_basic(&entry, &key);
        if (strcmp(key, "uris") != 0) continue;
        dbus_message_iter_next(&entry);
        dbus_message_iter_recurse(&entry, &variant);
        if (dbus_message_iter_get_arg_type(&variant) != DBUS_TYPE_ARRAY || dbus_message_iter_get_element_type(&variant) != DBUS_TYPE_STRING) return false;
        dbus_message_iter_recurse(&variant, uris);
        return true;
    }
    return false;
}

static void push_chosen(const char *id, DBusMessageIter *uris, bool any) {
    char *paths[NATIVE_APP_EVENT_CAP];
    const char *texts[NATIVE_APP_EVENT_CAP + 1] = { id };
    size_t n = 0;
    while (any && n < NATIVE_APP_EVENT_CAP && dbus_message_iter_get_arg_type(uris) == DBUS_TYPE_STRING) {
        const char *url = NULL;
        dbus_message_iter_get_basic(uris, &url);
        paths[n] = path_of(url);
        if (paths[n] != NULL) { texts[n + 1] = paths[n]; n++; }
        dbus_message_iter_next(uris);
    }
    native_push_event('c', texts, n + 1);
    while (n > 0) free(paths[--n]);
}

void native_dialog_closed(DBusMessage *msg) {
    const char *token = strrchr(dbus_message_get_path(msg), '/');
    unsigned number = 0;
    if (token == NULL || sscanf(token, "/phux%u", &number) != 1) return;
    NativeAsk *a = native_ask_by_number(false, number);
    /* The answer can come before the one to our call. */
    DBusMessageIter it, uris;
    if (a == NULL || (a->sender != NULL && !native_is_from(a, msg))) return;
    if (!dbus_message_iter_init(msg, &it) || dbus_message_iter_get_arg_type(&it) != DBUS_TYPE_UINT32) return;
    dbus_uint32_t status = 0;
    dbus_message_iter_get_basic(&it, &status);
    dbus_message_iter_next(&it);
    /* 0 is chosen. GTK says 2 (ended in another way), not 1 (cancelled), when Escape closes the dialog. */
    push_chosen(a->id, &uris, status == 0 && find_uris(&it, &uris));
    native_ask_drop(a);
}

#endif
