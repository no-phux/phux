/* Native tests of the bus side, with a notification daemon and a portal of their own. Run in dbus-run-session. */
#define NATIVE_BUS_BY_LINK /* the daemon here */
#include "bus_linux.h"

#include <poll.h>
#include <stdio.h>
#include <string.h>

static int g_failed = 0;
#define CHECK(cond) do { if (!(cond)) { g_failed++; fprintf(stderr, "%s:%d: %s\n", __FILE__, __LINE__, #cond); } } while (0)

static DBusConnection *g_daemon;
static dbus_uint32_t g_number = 6;
static char g_seen[4096]; /* what the daemon was asked */

/* Adds each argument to `g_seen`, containers in brackets. */
static void show(DBusMessageIter *it) {
    int type;
    for (; (type = dbus_message_iter_get_arg_type(it)) != DBUS_TYPE_INVALID; dbus_message_iter_next(it)) {
        char *at = g_seen + strlen(g_seen);
        size_t room = (size_t)(g_seen + sizeof g_seen - at);
        if (!dbus_type_is_basic(type)) {
            DBusMessageIter inner;
            dbus_message_iter_recurse(it, &inner);
            snprintf(at, room, "[");
            show(&inner);
            snprintf(g_seen + strlen(g_seen), 3, "] ");
            continue;
        }
        DBusBasicValue v = { 0 };
        dbus_message_iter_get_basic(it, &v);
        if (type == DBUS_TYPE_STRING) snprintf(at, room, "%s ", v.str);
        else if (type == DBUS_TYPE_BYTE) snprintf(at, room, "%c", v.byt != 0 ? v.byt : '$');
        else snprintf(at, room, "%d ", (int)v.i32);
    }
}

static DBusMessage *daemon_answer(DBusMessage *msg) {
    if (dbus_message_has_member(msg, "SaveFile")) return dbus_message_new_error(msg, "org.example.No", "no dialogs here");
    DBusMessage *out = dbus_message_new_method_return(msg);
    if (dbus_message_has_member(msg, "GetCapabilities")) {
        const char *caps[] = { "body", "actions", "inline-reply" }, **list = caps;
        dbus_message_append_args(out, DBUS_TYPE_ARRAY, DBUS_TYPE_STRING, &list, 3, DBUS_TYPE_INVALID);
    } else if (dbus_message_has_member(msg, "Notify")) {
        g_number++;
        dbus_message_append_args(out, DBUS_TYPE_UINT32, &g_number, DBUS_TYPE_INVALID);
    } else if (dbus_message_has_member(msg, "Read")) {
        const char *space = "", *key = "";
        dbus_message_get_args(msg, NULL, DBUS_TYPE_STRING, &space, DBUS_TYPE_STRING, &key, DBUS_TYPE_INVALID);
        if (strcmp(key, "reduced-motion") == 0) {
            dbus_message_unref(out);
            return dbus_message_new_error(msg, "org.freedesktop.portal.Error.NotFound", "an old portal");
        }
        bool gnome = strcmp(key, "enable-animations") == 0;
        DBusMessageIter it, outer, inner;
        dbus_uint32_t light = gnome ? 0 : 2;
        dbus_message_iter_init_append(out, &it);
        dbus_message_iter_open_container(&it, DBUS_TYPE_VARIANT, "v", &outer);
        dbus_message_iter_open_container(&outer, DBUS_TYPE_VARIANT, gnome ? "b" : "u", &inner);
        dbus_message_iter_append_basic(&inner, gnome ? DBUS_TYPE_BOOLEAN : DBUS_TYPE_UINT32, &light);
        dbus_message_iter_close_container(&outer, &inner);
        dbus_message_iter_close_container(&it, &outer);
    } else if (dbus_message_has_member(msg, "OpenFile")) {
        const char *handle = PORTAL_PATH "/request/x/phux1";
        dbus_message_append_args(out, DBUS_TYPE_OBJECT_PATH, &handle, DBUS_TYPE_INVALID);
    }
    return out;
}

static void daemon_turn(void) {
    dbus_connection_read_write(g_daemon, 10);
    for (DBusMessage *msg; (msg = dbus_connection_pop_message(g_daemon)) != NULL; dbus_message_unref(msg)) {
        if (dbus_message_get_type(msg) != DBUS_MESSAGE_TYPE_METHOD_CALL) continue;
        DBusMessageIter it;
        if (dbus_message_iter_init(msg, &it)) {
            snprintf(g_seen + strlen(g_seen), sizeof g_seen - strlen(g_seen), "%s ", dbus_message_get_member(msg));
            show(&it);
        }
        if (dbus_message_get_no_reply(msg)) continue;
        DBusMessage *out = daemon_answer(msg);
        dbus_connection_send(g_daemon, out, NULL);
        dbus_message_unref(out);
    }
    dbus_connection_flush(g_daemon);
}

/* What the daemon was asked since the last time. */
static const char *asked(void) {
    static char seen[sizeof g_seen];
    g_seen[0] = 0;
    for (int i = 0; i < 5; i++) daemon_turn();
    memcpy(seen, g_seen, sizeof seen);
    return seen;
}

/* The next event with its NULs shown as '|', or "" when none comes. */
static const char *take(void) {
    static char buf[1024];
    struct pollfd wake = { .fd = phux_native_app_wake_fd(), .events = POLLIN };
    uint64_t len = phux_native_app_event_len();
    for (int i = 0; i < 3 && len == 0; i++) {
        poll(&wake, 1, 50);
        len = phux_native_app_event_len();
    }
    CHECK(phux_native_app_event_take((uint8_t *)buf, len > 0 ? len - 1 : 0) == 0);
    CHECK(phux_native_app_event_take((uint8_t *)buf, sizeof buf - 1) == len);
    for (uint64_t i = 0; i < len; i++) if (buf[i] == 0) buf[i] = '|';
    buf[len] = 0;
    return buf;
}

static void signal_from(DBusConnection *bus, const char *member, dbus_uint32_t number, int type, const void *value) {
    DBusMessage *msg = dbus_message_new_signal(NOTES_PATH, NOTES, member);
    dbus_message_append_args(msg, DBUS_TYPE_UINT32, &number, type, value, DBUS_TYPE_INVALID);
    dbus_connection_send(bus, msg, NULL);
    dbus_message_unref(msg);
    dbus_connection_flush(bus);
}

static void dialog_response(const char *path, dbus_uint32_t status) {
    DBusMessage *msg = dbus_message_new_signal(path, PORTAL_REQUEST, "Response");
    DBusMessageIter it, dict, entry, variant, list;
    const char *key = "uris", *urls[] = { "file:///tmp/a%20b", "file:///tmp/%C3%BC", "https://x/", "file:///tmp/%FF" };
    dbus_message_iter_init_append(msg, &it);
    dbus_message_iter_append_basic(&it, DBUS_TYPE_UINT32, &status);
    dbus_message_iter_open_container(&it, DBUS_TYPE_ARRAY, "{sv}", &dict);
    dbus_message_iter_open_container(&dict, DBUS_TYPE_DICT_ENTRY, NULL, &entry);
    dbus_message_iter_append_basic(&entry, DBUS_TYPE_STRING, &key);
    dbus_message_iter_open_container(&entry, DBUS_TYPE_VARIANT, "as", &variant);
    dbus_message_iter_open_container(&variant, DBUS_TYPE_ARRAY, "s", &list);
    for (int i = 0; i < 4; i++) dbus_message_iter_append_basic(&list, DBUS_TYPE_STRING, &urls[i]);
    dbus_message_iter_close_container(&variant, &list);
    dbus_message_iter_close_container(&entry, &variant);
    dbus_message_iter_close_container(&dict, &entry);
    dbus_message_iter_close_container(&it, &dict);
    dbus_connection_send(g_daemon, msg, NULL);
    dbus_message_unref(msg);
    dbus_connection_flush(g_daemon);
}

#define POST(text) phux_native_notice_post((const uint8_t *)text, sizeof text)
#define WITHDRAW(text) phux_native_notice_withdraw((const uint8_t *)text, sizeof text)
#define CHOOSE(text) phux_native_choose((const uint8_t *)text, sizeof text)

static void check_notices(DBusConnection *other) {
    const char *yes = "approve", *open = "default", *text = "ls -l";
    dbus_uint32_t why = 1;
    CHECK(POST("ask\0T <1>\0a & <b>\0default\0Send\0approve\0Approve") == NATIVE_OK);
    CHECK(strcmp(asked(), "Notify Phux Blood 0  T <1> a &amp; &lt;b&gt; [default Open inline-reply Send approve Approve ] "
                          "[[desktop-entry [sh.phux.blood ] ] [sound-name [message-new-instant ] ] ] 30000 ") == 0);
    CHECK(strcmp(take(), "") == 0);
    signal_from(other, "ActionInvoked", 7, DBUS_TYPE_STRING, &yes);
    signal_from(g_daemon, "ActionInvoked", 9, DBUS_TYPE_STRING, &yes);
    CHECK(strcmp(take(), "") == 0);
    signal_from(g_daemon, "ActionInvoked", 7, DBUS_TYPE_STRING, &yes);
    signal_from(g_daemon, "ActionInvoked", 7, DBUS_TYPE_STRING, &open);
    signal_from(g_daemon, "NotificationReplied", 7, DBUS_TYPE_STRING, &text);
    CHECK(strcmp(take(), "nask|approve||") == 0);
    CHECK(strcmp(take(), "nask|||") == 0);
    CHECK(strcmp(take(), "nask|reply|ls -l|") == 0);

    /* The same id again takes the place of the first. */
    CHECK(POST("ask\0T\0b\0\0") == NATIVE_OK);
    CHECK(strncmp(asked(), "Notify Phux Blood 7 ", 20) == 0);
    CHECK(strcmp(take(), "") == 0);
    CHECK(WITHDRAW("ask") == NATIVE_OK && strcmp(asked(), "CloseNotification 8 ") == 0);
    signal_from(g_daemon, "ActionInvoked", 8, DBUS_TYPE_STRING, &open);
    CHECK(strcmp(take(), "") == 0);

    /* Withdrawn before the daemon has said its number. */
    CHECK(POST("b\0T\0b\0/tmp/x.oga\0") == NATIVE_OK && WITHDRAW("b") == NATIVE_OK);
    CHECK(strstr(asked(), "[sound-file [/tmp/x.oga ] ]") != NULL && strcmp(take(), "") == 0);
    CHECK(strcmp(asked(), "CloseNotification 9 ") == 0);

    CHECK(POST("c\0T\0b\0\0") == NATIVE_OK);
    asked();
    CHECK(strcmp(take(), "") == 0);
    signal_from(g_daemon, "NotificationClosed", 10, DBUS_TYPE_UINT32, &why);
    signal_from(g_daemon, "ActionInvoked", 10, DBUS_TYPE_STRING, &open);
    CHECK(strcmp(take(), "") == 0);
    CHECK(POST("c\0T\0b\0") == NATIVE_ERR_INVALID_ARG && POST("c\0T\0b\0\0\0one") == NATIVE_ERR_INVALID_ARG);
    CHECK(POST("c\0\xff\0b\0\0") == NATIVE_ERR_INVALID_ARG);
}

static void check_dialogs(void) {
    CHECK(CHOOSE("pic\0m\0Pick\0Use\0/tmp\0\0png\0jp2") == NATIVE_OK);
    CHECK(strcmp(asked(), "OpenFile  Pick [[handle_token [phux1 ] ] [accept_label [Use ] ] [current_folder [[/tmp$] ] ] "
                          "[directory [0 ] ] [multiple [1 ] ] [filters [[[.png, .jp2 [[0 *.[pP][nN][gG] ] [0 *.[jJ][pP]2 ] ] ] ] ] ] ] ") == 0);
    dialog_response(PORTAL_PATH "/request/x/phux2", 0);
    dialog_response(PORTAL_PATH "/request/x/phux1", 0);
    dialog_response(PORTAL_PATH "/request/x/phux1", 0);
    CHECK(strcmp(take(), "cpic|/tmp/a b|/tmp/ü|") == 0);
    CHECK(strcmp(take(), "") == 0);

    CHECK(CHOOSE("dir\0d\0\0\0\0") == NATIVE_OK);
    CHECK(strcmp(asked(), "OpenFile   [[handle_token [phux2 ] ] [directory [1 ] ] [multiple [0 ] ] ] ") == 0);
    dialog_response(PORTAL_PATH "/request/x/phux2", 2);
    CHECK(strcmp(take(), "cdir|") == 0);

    CHECK(CHOOSE("out\0s\0Save\0\0\0a.txt") == NATIVE_OK);
    CHECK(strcmp(asked(), "SaveFile  Save [[handle_token [phux3 ] ] [current_name [a.txt ] ] ] ") == 0);
    CHECK(strcmp(take(), "fout|no dialogs here|") == 0);
}

static void setting_changed(const char *key, dbus_uint32_t value) {
    DBusMessage *msg = dbus_message_new_signal(PORTAL_PATH, "org.freedesktop.portal.Settings", "SettingChanged");
    const char *space = "org.freedesktop.appearance";
    DBusMessageIter it, inner;
    dbus_message_append_args(msg, DBUS_TYPE_STRING, &space, DBUS_TYPE_STRING, &key, DBUS_TYPE_INVALID);
    dbus_message_iter_init_append(msg, &it);
    dbus_message_iter_open_container(&it, DBUS_TYPE_VARIANT, "u", &inner);
    dbus_message_iter_append_basic(&inner, DBUS_TYPE_UINT32, &value);
    dbus_message_iter_close_container(&it, &inner);
    dbus_connection_send(g_daemon, msg, NULL);
    dbus_message_unref(msg);
    dbus_connection_flush(g_daemon);
}

static void check_look(void) {
    CHECK(phux_native_watch_look() == NATIVE_OK);
    CHECK(strcmp(asked(), "Read org.freedesktop.appearance color-scheme Read org.freedesktop.appearance reduced-motion ") == 0);
    CHECK(strcmp(take(), "dlight|") == 0);
    CHECK(strcmp(asked(), "Read org.gnome.desktop.interface enable-animations ") == 0);
    CHECK(strcmp(take(), "dstill|") == 0);
    setting_changed("reduced-motion", 0);
    CHECK(strcmp(take(), "dmoving|") == 0);
    setting_changed("reduced-motion", 1);
    CHECK(strcmp(take(), "dstill|") == 0);
    setting_changed("color-scheme", 1);
    CHECK(strcmp(take(), "ddark|") == 0);
    setting_changed("contrast", 1);
    CHECK(strcmp(take(), "") == 0);
    setting_changed("color-scheme", 0);
    CHECK(strcmp(take(), "ddark|") == 0);
}

int main(void) {
    CHECK(phux_native_app_wake_fd() == -1 && POST("a\0a\0a\0\0") == NATIVE_ERR_UNSUPPORTED);
#ifdef NATIVE_BUS_LIBRARY /* one that is not there */
    CHECK(phux_native_app_start() == NATIVE_ERR_UNSUPPORTED && phux_native_app_start() == NATIVE_ERR_UNSUPPORTED);
    CHECK(POST("a\0a\0a\0\0") == NATIVE_ERR_UNSUPPORTED && CHOOSE("a\0\0\0\0\0\0") == NATIVE_ERR_UNSUPPORTED);
    CHECK(phux_native_app_wake_fd() == -1 && phux_native_app_event_len() == 0);
    if (g_failed == 0) puts("app_linux without libdbus: ok");
    return g_failed != 0;
#endif
    g_daemon = dbus_bus_get_private(DBUS_BUS_SESSION, NULL);
    DBusConnection *other = dbus_bus_get_private(DBUS_BUS_SESSION, NULL);
    if (g_daemon == NULL || other == NULL) return 1;
    dbus_bus_request_name(g_daemon, NOTES, 0, NULL);
    dbus_bus_request_name(g_daemon, PORTAL, 0, NULL);
    CHECK(phux_native_app_start() == NATIVE_OK && phux_native_app_start() == NATIVE_OK);
    asked();
    CHECK(strcmp(take(), "") == 0);
    check_notices(other);
    check_dialogs();
    check_look();
    if (g_failed == 0) puts("app_linux: ok");
    return g_failed != 0;
}
