/* Native tests of what a screen reader asks and hears. This program has the window, in the place of `ui`, and is the
 * reader too; one bus is the session's and the readers'. Run in dbus-run-session. */
#define NATIVE_BUS_BY_LINK
#include "bus_linux.h"
#include "ui_linux_tap.h"

#include <errno.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int g_failed = 0;
#define CHECK(cond) do { if (!(cond)) { g_failed++; fprintf(stderr, "%s:%d: %s\n", __FILE__, __LINE__, #cond); } } while (0)
#define SAYS(got, want) do { const char *g = (got); if (strcmp(g, want) != 0) { g_failed++; fprintf(stderr, "%s:%d: %s\n", __FILE__, __LINE__, g); } } while (0)

static UiLinuxTap g_tap;
static UiLinuxNative g_window = { .host = 7, .window = 1, .scale = 2 }; /* as on an X11 that is not there */
static uint64_t g_pressed;
void blood_linux_tap(UiLinuxTap tap) { g_tap = tap; }
bool blood_linux_native(uint64_t host, UiLinuxNative *out) { *out = g_window; return host == g_window.host; }
void blood_linux_ime(uint64_t host, const char *preedit, int32_t caret, const char *commit) { (void)host; (void)preedit; (void)caret; (void)commit; }
uint64_t blood_ui_post_event(uint64_t host, uint64_t kind, uint64_t mods, int64_t a, int64_t b) {
    g_pressed = host == 7 && kind == 17 ? mods * 1000 + (uint64_t)a + (uint64_t)b : 0;
    return 1;
}

static DBusConnection *g_us;
static bool g_reads = false;
static char g_app[64], g_heard[4096];

static void show(DBusMessageIter *it, char *out, size_t room) {
    int type;
    for (; (type = dbus_message_iter_get_arg_type(it)) != DBUS_TYPE_INVALID; dbus_message_iter_next(it)) {
        size_t at = strlen(out);
        DBusBasicValue v = { 0 };
        DBusMessageIter inner;
        if (dbus_type_is_basic(type)) dbus_message_iter_get_basic(it, &v);
        if (type == DBUS_TYPE_STRING || type == DBUS_TYPE_OBJECT_PATH) {
            const char *tail = type == DBUS_TYPE_STRING ? v.str : strrchr(v.str, '/');
            snprintf(out + at, room - at, "%s ", tail[0] == ':' ? "app" : tail);
        } else if (dbus_type_is_basic(type)) snprintf(out + at, room - at, "%d ", (int)v.i32);
        else {
            dbus_message_iter_recurse(it, &inner);
            show(&inner, out, room);
        }
    }
}

static void serve(DBusMessage *msg) {
    DBusMessage *out = dbus_message_new_method_return(msg);
    if (dbus_message_has_member(msg, "GetAddress")) {
        const char *address = getenv("DBUS_SESSION_BUS_ADDRESS");
        dbus_message_append_args(out, DBUS_TYPE_STRING, &address, DBUS_TYPE_INVALID);
    } else if (dbus_message_has_member(msg, "GetAll")) {
        DBusMessageIter it, dict;
        dbus_bool_t on = g_reads, off = FALSE;
        dbus_message_iter_init_append(out, &it);
        dbus_message_iter_open_container(&it, DBUS_TYPE_ARRAY, "{sv}", &dict);
        native_put_entry(&dict, "IsEnabled", DBUS_TYPE_BOOLEAN, &off);
        native_put_entry(&dict, "ScreenReaderEnabled", DBUS_TYPE_BOOLEAN, &on);
        dbus_message_iter_close_container(&it, &dict);
    } else if (dbus_message_has_member(msg, "Embed")) snprintf(g_app, sizeof g_app, "%s", dbus_message_get_sender(msg));
    if (!dbus_message_get_no_reply(msg)) dbus_connection_send(g_us, out, NULL);
    dbus_message_unref(out);
}

/* The app and we take turns. The answer to call `serial` goes into `answer`. */
static void turns(dbus_uint32_t serial, char *answer, size_t room) {
    for (int i = 0; i < 20; i++) {
        (void)phux_native_app_event_len();
        dbus_connection_read_write(g_us, 5);
        for (DBusMessage *msg; (msg = dbus_connection_pop_message(g_us)) != NULL; dbus_message_unref(msg)) {
            DBusMessageIter it;
            bool ours = serial != 0 && dbus_message_get_reply_serial(msg) == serial;
            if (dbus_message_get_type(msg) == DBUS_MESSAGE_TYPE_METHOD_CALL) serve(msg);
            else if (ours && dbus_message_get_type(msg) == DBUS_MESSAGE_TYPE_ERROR) snprintf(answer, room, "error");
            else if (ours && dbus_message_iter_init(msg, &it)) show(&it, answer, room);
            else if (dbus_message_has_sender(msg, g_app) && dbus_message_iter_init(msg, &it)) {
                size_t at = strlen(g_heard);
                snprintf(g_heard + at, sizeof g_heard - at, "%s%s ", strrchr(dbus_message_get_path(msg), '/') + 1, dbus_message_get_member(msg));
                show(&it, g_heard + strlen(g_heard), sizeof g_heard - strlen(g_heard));
                strcat(g_heard, "\n");
            }
            if (ours) i = 20;
        }
    }
}

/* What was heard since the last time. */
static const char *heard(void) {
    static char out[sizeof g_heard];
    turns(0, NULL, 0);
    strcpy(out, g_heard);
    g_heard[0] = 0;
    return out;
}

/* Asks `path` in the app. After `name` come pairs of a type and a value, then 0. */
static const char *ask(const char *path, const char *face, const char *name, ...) {
    static char out[1024];
    char whole[128];
    snprintf(whole, sizeof whole, "/org/a11y/atspi/accessible/%s", path);
    DBusMessage *msg = dbus_message_new_method_call(g_app, whole, face, name);
    va_list args;
    va_start(args, name);
    int type = va_arg(args, int);
    if (type != 0) dbus_message_append_args_valist(msg, type, args);
    va_end(args);
    dbus_uint32_t serial = 0;
    dbus_connection_send(g_us, msg, &serial);
    dbus_message_unref(msg);
    out[0] = 0;
    turns(serial, out, sizeof out);
    return out;
}
#define INT(n) DBUS_TYPE_INT32, &(dbus_int32_t){ n }
#define UINT(n) DBUS_TYPE_UINT32, &(dbus_uint32_t){ n }
#define CALL(path, face, ...) ask(path, "org.a11y.atspi." face, __VA_ARGS__, 0)
static const char *get(const char *path, const char *name) {
    const char *face = "org.a11y.atspi.Accessible";
    return ask(path, "org.freedesktop.DBus.Properties", "Get", DBUS_TYPE_STRING, &face, DBUS_TYPE_STRING, &name, 0);
}

static void reader_runs(bool on) {
    DBusMessage *msg = dbus_message_new_signal("/org/a11y/bus", "org.freedesktop.DBus.Properties", "PropertiesChanged");
    g_reads = on;
    dbus_connection_send(g_us, msg, NULL);
    dbus_message_unref(msg);
    turns(0, NULL, 0);
}

#define ENABLED (1uLL << NATIVE_IS_ENABLED)
#define FOCUSED (1uLL << NATIVE_IS_FOCUSED)
/* A window with a terminal, a field, and maybe a button. */
static void tell(const char *screen, const char *field, bool in_field, uint64_t count) {
    char text[256] = "Title";
    uint32_t at[5] = { 0 }, len = 6;
    const char *all[] = { NULL, "pane", screen, "name", field };
    for (int i = 1; i < 5; i++) { at[i] = len; strcpy(text + len, all[i]); len += (uint32_t)strlen(all[i]) + 1; }
    NativeNode nodes[] = {
        { .states = ENABLED, .w = 100, .h = 50, .role = 23 },
        { .id = 5, .states = ENABLED | (in_field ? 0 : FOCUSED), .x = 10, .y = 10, .w = 80, .h = 20, .row = 10, .role = 60, .name = at[1], .text = at[2] },
        { .id = 6, .states = ENABLED | 1uLL << NATIVE_IS_EDITABLE | (in_field ? FOCUSED : 0), .y = 30, .w = 100, .h = 10, .role = 79, .name = at[3], .text = at[4] },
        { .id = 9, .states = ENABLED, .y = 40, .w = 100, .h = 10, .role = 43, .name = at[3], .place = 2, .of = 3, .presses = 1 },
    };
    phux_native_tell_reader(7, nodes, count, (const uint8_t *)text, len);
}

static void check_questions(void) {
    SAYS(get("root", "Name"), "reader_tests ");
    SAYS(get("root", "ChildCount"), "1 ");
    SAYS(CALL("root", "Accessible", "GetChildAtIndex", INT(0)), "app /0 ");
    SAYS(CALL("root", "Accessible", "GetChildAtIndex", INT(1)), " /null ");
    SAYS(get("w7/0", "Name"), "Title ");
    SAYS(get("w7/0", "Parent"), "app /root ");
    SAYS(CALL("w7/0", "Accessible", "GetChildren"), "app /5 app /6 app /9 ");
    SAYS(CALL("w7/9", "Accessible", "GetIndexInParent"), "2 ");
    SAYS(CALL("w7/9", "Accessible", "GetAttributes"), "posinset 2 setsize 3 ");
    SAYS(CALL("w7/9", "Accessible", "GetInterfaces"), "org.a11y.atspi.Accessible org.a11y.atspi.Component org.a11y.atspi.Action ");
    SAYS(CALL("w7/9", "Text", "GetText", INT(0), INT(-1)), "error");
    SAYS(CALL("w7/8", "Accessible", "GetRole"), "error");
    SAYS(CALL("w7/9", "Action", "DoAction", INT(0)), "1 ");
    CHECK(g_pressed == 1009);
}

static void check_places_and_texts(void) {
    SAYS(CALL("w7/5", "Component", "GetExtents", UINT(1)), "20 20 160 40 ");
    SAYS(CALL("w7/0", "Component", "GetAccessibleAtPoint", INT(5), INT(65), UINT(1)), "app /6 ");
    SAYS(CALL("w7/0", "Component", "GetAccessibleAtPoint", INT(500), INT(65), UINT(1)), " /null ");
    SAYS(CALL("w7/5", "Text", "GetText", INT(1), INT(2)), "\xc3\xa4 ");
    SAYS(CALL("w7/5", "Text", "GetStringAtOffset", INT(5), UINT(3)), "two 3 6 ");
    SAYS(CALL("w7/5", "Text", "GetRangeExtents", INT(3), INT(6), UINT(1)), "20 40 160 20 ");
    SAYS(CALL("w7/5", "Text", "GetOffsetAtPoint", INT(30), INT(45), UINT(1)), "3 ");
    SAYS(CALL("w7/6", "Text", "GetSelection", INT(0)), "4 4 ");
}

int main(void) {
    g_us = dbus_bus_get_private(DBUS_BUS_SESSION, NULL);
    if (g_us == NULL) return 1;
    dbus_bus_request_name(g_us, "org.a11y.Bus", 0, NULL);
    dbus_bus_request_name(g_us, "org.a11y.atspi.Registry", 0, NULL);
    dbus_bus_add_match(g_us, "type='signal',path_namespace='/org/a11y/atspi/accessible'", NULL);
    CHECK(phux_native_app_start() == NATIVE_OK);
    program_invocation_short_name = (char[]){ "reader_tests" };
    g_tap(&g_window, UI_TAP_OPENED, NULL);
    turns(0, NULL, 0);
    CHECK(phux_native_has_reader() == 0);
    reader_runs(true);
    CHECK(phux_native_has_reader() == 1);

    tell("x\xc3\xa4\ntwo", "name", false, 4);
    SAYS(heard(), "rootChildrenChanged add 0 0 app /0 \n5StateChanged focused 1 0 0 \n");
    check_questions();
    check_places_and_texts();

    tell("x\xc3\xb6\ntwo", "name", false, 4);
    SAYS(heard(), "5TextChanged delete 1 1 \xc3\xa4 \n5TextChanged insert 1 1 \xc3\xb6 \n");
    tell("x\xc3\xb6\ntwo", "name", false, 4);
    SAYS(heard(), "");
    tell("x\xc3\xb6\ntwo", "name", true, 3);
    SAYS(heard(), "0ChildrenChanged remove 2 0 app /9 \n5StateChanged focused 0 0 0 \n6StateChanged focused 1 0 0 \n");
    g_tap(&g_window, UI_TAP_CURSOR, &(UiImeCursor){ .sel_start = 2, .sel_end = 3 });
    tell("x\xc3\xb6\ntwo", "names", true, 3);
    SAYS(heard(), "6TextChanged insert 4 1 s \n6TextCaretMoved  3 0 0 \n");

    reader_runs(false);
    CHECK(phux_native_has_reader() == 0);
    reader_runs(true);
    tell("", "", false, 3);
    (void)heard();
    g_tap(&g_window, UI_TAP_CLOSED, NULL);
    SAYS(heard(), "rootChildrenChanged remove 0 0 app /0 \n");
    SAYS(get("root", "ChildCount"), "0 ");
    if (g_failed == 0) puts("reader_linux: ok");
    return g_failed != 0;
}
