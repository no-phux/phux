/* File dialogs (the FileChooser portal). See ../app_native.h. */
#include "bus_linux.h"

#ifdef NATIVE_HAS_BUS
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static uint32_t g_dialogs = 0;

static void put_flag_entry(DBusMessageIter *dict, const char *key, bool on) {
    dbus_bool_t value = on;
    native_put_entry(dict, key, DBUS_TYPE_BOOLEAN, &value);
}

static void put_bytes_entry(DBusMessageIter *dict, const char *key, const char *path) {
    if (path[0] == 0) return;
    DBusMessageIter entry, variant, bytes;
    dbus_message_iter_open_container(dict, DBUS_TYPE_DICT_ENTRY, NULL, &entry);
    native_put_text(&entry, key);
    dbus_message_iter_open_container(&entry, DBUS_TYPE_VARIANT, "ay", &variant);
    dbus_message_iter_open_container(&variant, DBUS_TYPE_ARRAY, "y", &bytes);
    /* The portal wants the NUL too. */
    dbus_message_iter_append_fixed_array(&bytes, DBUS_TYPE_BYTE, &path, (int)strlen(path) + 1);
    dbus_message_iter_close_container(&variant, &bytes);
    dbus_message_iter_close_container(&entry, &variant);
    dbus_message_iter_close_container(dict, &entry);
}

/* A glob that takes both cases of each letter. */
static void put_glob(DBusMessageIter *globs, const char *extension) {
    char glob[256] = "*.";
    size_t at = 2;
    for (const char *c = extension; *c != 0 && at + 5 < sizeof glob; c++) {
        char upper = *c >= 'a' && *c <= 'z' ? (char)(*c - 32) : *c;
        char lower = *c >= 'A' && *c <= 'Z' ? (char)(*c + 32) : *c;
        if (upper == lower) glob[at++] = *c;
        else at += (size_t)snprintf(glob + at, sizeof glob - at, "[%c%c]", lower, upper);
    }
    glob[at] = 0;
    DBusMessageIter pair;
    dbus_uint32_t is_glob = 0;
    dbus_message_iter_open_container(globs, DBUS_TYPE_STRUCT, NULL, &pair);
    dbus_message_iter_append_basic(&pair, DBUS_TYPE_UINT32, &is_glob);
    native_put_text(&pair, glob);
    dbus_message_iter_close_container(globs, &pair);
}

static void put_filter_entry(DBusMessageIter *dict, const char *const *extensions, size_t n) {
    if (n == 0) return;
    char name[256] = "";
    for (size_t i = 0; i < n; i++) {
        size_t at = strlen(name);
        snprintf(name + at, sizeof name - at, "%s.%s", i > 0 ? ", " : "", extensions[i]);
    }
    DBusMessageIter entry, variant, filters, filter, globs;
    dbus_message_iter_open_container(dict, DBUS_TYPE_DICT_ENTRY, NULL, &entry);
    native_put_text(&entry, "filters");
    dbus_message_iter_open_container(&entry, DBUS_TYPE_VARIANT, "a(sa(us))", &variant);
    dbus_message_iter_open_container(&variant, DBUS_TYPE_ARRAY, "(sa(us))", &filters);
    dbus_message_iter_open_container(&filters, DBUS_TYPE_STRUCT, NULL, &filter);
    native_put_text(&filter, name);
    dbus_message_iter_open_container(&filter, DBUS_TYPE_ARRAY, "(us)", &globs);
    for (size_t i = 0; i < n; i++) put_glob(&globs, extensions[i]);
    dbus_message_iter_close_container(&filter, &globs);
    dbus_message_iter_close_container(&filters, &filter);
    dbus_message_iter_close_container(&variant, &filters);
    dbus_message_iter_close_container(&entry, &variant);
    dbus_message_iter_close_container(dict, &entry);
}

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
    size_t n = native_split(encoded, len, f);
    if (n < 6) return NATIVE_ERR_INVALID_ARG;
    bool save = strchr(f[1], 's') != NULL;
    DBusMessage *msg = dbus_message_new_method_call(PORTAL, PORTAL_PATH, "org.freedesktop.portal.FileChooser", save ? "SaveFile" : "OpenFile");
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
    native_put_text(&it, f[2]);
    dbus_message_iter_open_container(&it, DBUS_TYPE_ARRAY, "{sv}", &dict);
    native_put_text_entry(&dict, "handle_token", token);
    native_put_text_entry(&dict, "accept_label", f[3]);
    put_bytes_entry(&dict, "current_folder", f[4]);
    if (save) native_put_text_entry(&dict, "current_name", f[5]);
    else {
        put_flag_entry(&dict, "directory", strchr(f[1], 'd') != NULL);
        put_flag_entry(&dict, "multiple", strchr(f[1], 'm') != NULL);
    }
    put_filter_entry(&dict, f + 6, n - 6);
    dbus_message_iter_close_container(&it, &dict);
    return native_call(msg, dialog_answered, a);
}

static int hex(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    c = (char)(c | 32);
    return c >= 'a' && c <= 'f' ? c - 'a' + 10 : -1;
}

/* The path of a file URL, or NULL. Paths that are not UTF-8 are left out, as elsewhere in the app. */
static char *path_of(const char *url) {
    if (strncmp(url, "file://", 7) != 0) return NULL;
    url = strchr(url + 7, '/');
    char *path = url != NULL ? malloc(strlen(url) + 1) : NULL;
    if (path == NULL) return NULL;
    char *at = path;
    while (*url != 0) {
        int high = *url == '%' ? hex(url[1]) : -1;
        int low = high >= 0 ? hex(url[2]) : -1;
        *at++ = low >= 0 ? (char)(high * 16 + low) : *url;
        url += low >= 0 ? 3 : 1;
    }
    *at = 0;
    if (memchr(path, 0, (size_t)(at - path)) == NULL && dbus_validate_utf8(path, NULL)) return path;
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
