/* Screen readers. While one runs, the app is on their bus (AT-SPI): it answers there for its windows and says what
 * changed. What the windows hold comes from `phux_native_tell_reader`. See ../app_native.h. */
#include "reader_linux.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef NATIVE_HAS_BUS

#define BUS      "org.a11y.Bus"
#define BUS_PATH "/org/a11y/bus"
#define SPI      "org.a11y.atspi."
#define COUNT(list) (sizeof(list) / sizeof(list)[0])

typedef DBusMessageIter It;

DBusConnection *native_reader = NULL;

/* ---- Writing ---- */

void reader_put(It *it, int type, const void *v) { dbus_message_iter_append_basic(it, type, v); }
void reader_put_int(It *it, int32_t v) { reader_put(it, DBUS_TYPE_INT32, &v); }
void reader_put_said(It *it, const char *text) { native_put_text(it, dbus_validate_utf8(text, NULL) ? text : ""); }

void reader_put_place(It *it, const char *name, const char *path) {
    It pair;
    dbus_message_iter_open_container(it, DBUS_TYPE_STRUCT, NULL, &pair);
    native_put_text(&pair, name);
    reader_put(&pair, DBUS_TYPE_OBJECT_PATH, &path);
    dbus_message_iter_close_container(it, &pair);
}

void reader_put_ref(It *it, Ref r) {
    char path[96];
    reader_path(r, path);
    reader_put_place(it, dbus_bus_get_unique_name(native_reader), path);
}

/* ---- Events ---- */

/* About `child`, or else `text`, or else nothing. */
static void tell(Ref r, const char *kind, const char *what, const char *detail, int32_t a, int32_t b, const char *text, const Ref *child) {
    char path[96], face[64];
    reader_path(r, path);
    snprintf(face, sizeof face, SPI "Event.%s", kind);
    DBusMessage *msg = dbus_message_new_signal(path, face, what);
    if (msg == NULL) return;
    It it, any, none;
    dbus_message_iter_init_append(msg, &it);
    native_put_text(&it, detail);
    reader_put_int(&it, a);
    reader_put_int(&it, b);
    dbus_message_iter_open_container(&it, DBUS_TYPE_VARIANT, child != NULL ? "(so)" : text != NULL ? "s" : "i", &any);
    if (child != NULL) reader_put_ref(&any, *child);
    else if (text != NULL) reader_put_said(&any, text);
    else reader_put_int(&any, 0);
    dbus_message_iter_close_container(&it, &any);
    dbus_message_iter_open_container(&it, DBUS_TYPE_ARRAY, "{sv}", &none);
    dbus_message_iter_close_container(&it, &none);
    dbus_connection_send(native_reader, msg, NULL);
    dbus_message_unref(msg);
}

static void tell_child(Ref r, const char *what) { tell(reader_parent(r), "Object", "ChildrenChanged", what, reader_index(r), 0, NULL, &r); }

static void tell_states(Ref r, uint64_t was) {
    static const struct { int state; const char *name; } STATES[] = {
        { NATIVE_IS_ACTIVE, "active" }, { NATIVE_IS_CHECKED, "checked" }, { NATIVE_IS_ENABLED, "enabled" }, { NATIVE_IS_EXPANDED, "expanded" },
        { NATIVE_IS_SELECTED, "selected" }, { NATIVE_IS_SENSITIVE, "sensitive" }, { NATIVE_IS_MIXED, "indeterminate" },
    };
    uint64_t changed = was ^ node(r)->states;
    if ((changed >> NATIVE_IS_ACTIVE & 1) != 0) tell(r, "Window", is(r, NATIVE_IS_ACTIVE) ? "Activate" : "Deactivate", "", 0, 0, reader_name(r), NULL);
    for (size_t i = 0; i < COUNT(STATES); i++) {
        if ((changed >> STATES[i].state & 1) != 0) tell(r, "Object", "StateChanged", STATES[i].name, is(r, STATES[i].state), 0, NULL, NULL);
    }
}

/* One change in the middle, as a reader wants it for typing: what is the same at both ends is not said. */
static void tell_text(Ref r, const char *was, const char *now) {
    size_t head = 0, tail = 0, was_len = strlen(was), len = strlen(now);
    while (was[head] != 0 && was[head] == now[head]) head++;
    while (head > 0 && !(starts(was[head]) && starts(now[head]))) head--;
    while (tail < was_len - head && tail < len - head && was[was_len - tail - 1] == now[len - tail - 1]) tail++;
    while (tail > 0 && !starts(now[len - tail])) tail--;
    char *gone = strndup(was + head, was_len - head - tail), *come = strndup(now + head, len - head - tail);
    int32_t at = reader_chars(now, head);
    if (gone != NULL && gone[0] != 0) tell(r, "Object", "TextChanged", "delete", at, reader_chars(gone, strlen(gone)), gone, NULL);
    if (come != NULL && come[0] != 0) tell(r, "Object", "TextChanged", "insert", at, reader_chars(come, strlen(come)), come, NULL);
    free(gone);
    free(come);
}

static void tell_changed(Ref r, Ref was) {
    const char *before = reader_text(was), *text = reader_text(r), *about = said(r.w, node(r)->about);
    tell_states(r, node(was)->states);
    if (strcmp(reader_name(was), reader_name(r)) != 0) tell(r, "Object", "PropertyChange", "accessible-name", 0, 0, reader_name(r), NULL);
    if (strcmp(said(was.w, node(was)->about), about) != 0) tell(r, "Object", "PropertyChange", "accessible-description", 0, 0, about, NULL);
    if (before != NULL && text != NULL && strcmp(before, text) != 0) tell_text(r, before, text);
}

static Ref focus_of(NativeWindow *w) {
    uint64_t at = 0;
    while (at < w->count && !is((Ref){ w, at }, NATIVE_IS_FOCUSED)) at++;
    return at < w->count ? (Ref){ w, at } : (Ref){ 0 };
}

static void tell_focus(NativeWindow *w, NativeWindow *was) {
    Ref before = focus_of(was), now = focus_of(w);
    uint64_t left = before.w != NULL ? node(before)->id : 0;
    if (left == (now.w != NULL ? node(now)->id : 0)) return;
    if (before.w != NULL && reader_find(w, left, before.at) >= 0) tell(before, "Object", "StateChanged", "focused", 0, 0, NULL, NULL);
    if (now.w != NULL) tell(now, "Object", "StateChanged", "focused", 1, 0, NULL, NULL);
}

/* Of what comes or goes with all that is in it, only the outermost is said. */
static void tell_only_in(NativeWindow *w, const NativeWindow *other, const char *what) {
    for (uint64_t i = 0; i < w->count; i++) {
        if (reader_find(other, w->nodes[i].id, i) >= 0) continue;
        if (i == 0 || reader_find(other, w->nodes[w->nodes[i].parent].id, 0) >= 0) tell_child((Ref){ w, i }, what);
    }
}

static void tell_caret(NativeWindow *w) {
    Ref field = focus_of(w);
    int32_t at[2];
    w->caret_moved = false;
    if (!is(field, NATIVE_IS_EDITABLE)) return;
    reader_selected(field, at);
    tell(field, "Object", "TextCaretMoved", "", at[1], 0, NULL, NULL);
}

void reader_forget(NativeWindow *w) {
    free(w->nodes);
    free(w->said);
    w->nodes = NULL;
    w->said = NULL;
    w->count = w->said_len = 0;
}

int32_t phux_native_has_reader(void) { return native_reader != NULL; }

/* Takes over what is in the window now, and tells what is new. */
static void tell_new(NativeWindow *w, const NativeWindow *now) {
    NativeWindow was = *w;
    w->nodes = now->nodes;
    w->said = now->said;
    w->count = now->count;
    w->said_len = now->said_len;
    tell_only_in(&was, w, "remove");
    tell_only_in(w, &was, "add");
    for (uint64_t i = 0; i < w->count; i++) {
        int64_t before = reader_find(&was, w->nodes[i].id, i);
        if (before >= 0) tell_changed((Ref){ w, i }, (Ref){ &was, (uint64_t)before });
    }
    tell_focus(w, &was);
    reader_forget(&was);
}

void phux_native_tell_reader(uint64_t window, const NativeNode *nodes, uint64_t count, const uint8_t *text, uint64_t len) {
    NativeWindow *w = native_window(window);
    if (w == NULL || native_reader == NULL || count == 0 || len == 0) return;
    bool same = w->count == count && w->said_len == len && memcmp(w->nodes, nodes, count * sizeof *nodes) == 0 && memcmp(w->said, text, len) == 0;
    if (!same) {
        NativeWindow now = { .nodes = malloc(count * sizeof *nodes), .said = malloc(len), .count = count, .said_len = len };
        if (now.nodes == NULL || now.said == NULL) { reader_forget(&now); return; }
        memcpy(now.nodes, nodes, count * sizeof *nodes);
        memcpy(now.said, text, len);
        tell_new(w, &now);
    }
    if (w->caret_moved) tell_caret(w);
    dbus_connection_flush(native_reader);
}

/* Comes before the text that it is in, so it waits for that. */
void native_reader_cursor(NativeWindow *w, const UiImeCursor *at) {
    w->caret_moved |= w->selected[0] != at->sel_start || w->selected[1] != at->sel_end;
    w->selected[0] = at->sel_start;
    w->selected[1] = at->sel_end;
}

void native_reader_close(NativeWindow *w) {
    if (native_reader != NULL && w->count > 0) {
        tell_child((Ref){ w, 0 }, "remove");
        dbus_connection_flush(native_reader);
    }
    reader_forget(w);
}

/* ---- The bus of the readers ---- */

static void leave(void) {
    if (native_reader == NULL) return;
    dbus_connection_close(native_reader);
    dbus_connection_unref(native_reader);
    native_reader = NULL;
    for (NativeWindow *w = native_windows; w != NULL; w = w->next) reader_forget(w);
}

static void join(const char *address) {
    native_reader = dbus_connection_open_private(address, NULL);
    if (native_reader == NULL) return;
    dbus_connection_set_exit_on_disconnect(native_reader, FALSE);
    int fd = -1;
    DBusMessage *msg = dbus_message_new_method_call(SPI "Registry", READER_ROOT, SPI "Socket", "Embed");
    bool ok = msg != NULL && dbus_bus_register(native_reader, NULL) && dbus_connection_add_filter(native_reader, reader_asked, NULL, NULL)
        && dbus_connection_get_unix_fd(native_reader, &fd);
    if (ok) {
        It it;
        native_watch(fd);
        dbus_message_iter_init_append(msg, &it);
        reader_put_ref(&it, (Ref){ 0 });
        dbus_message_set_no_reply(msg, TRUE);
        dbus_connection_send(native_reader, msg, NULL);
        dbus_connection_flush(native_reader);
    }
    if (msg != NULL) dbus_message_unref(msg);
    if (!ok) leave();
}

static void address_said(DBusPendingCall *pending, void *data) {
    (void)data;
    DBusMessage *msg = native_answer_to(pending, NULL);
    const char *address = NULL;
    if (msg == NULL) return;
    if (native_reader == NULL && dbus_message_get_args(msg, NULL, DBUS_TYPE_STRING, &address, DBUS_TYPE_INVALID)) join(address);
    dbus_message_unref(msg);
}

/* Whether one of them is true: that something reads the screen, or wants to. */
static bool is_wanted(DBusMessage *msg) {
    It it, dict, entry, value;
    if (!dbus_message_iter_init(msg, &it) || dbus_message_iter_get_arg_type(&it) != DBUS_TYPE_ARRAY) return false;
    bool wanted = false;
    for (dbus_message_iter_recurse(&it, &dict); dbus_message_iter_get_arg_type(&dict) == DBUS_TYPE_DICT_ENTRY; dbus_message_iter_next(&dict)) {
        dbus_bool_t on = FALSE;
        dbus_message_iter_recurse(&dict, &entry);
        dbus_message_iter_next(&entry);
        dbus_message_iter_recurse(&entry, &value);
        if (dbus_message_iter_get_arg_type(&value) == DBUS_TYPE_BOOLEAN) dbus_message_iter_get_basic(&value, &on);
        wanted |= on;
    }
    return wanted;
}

static void status_said(DBusPendingCall *pending, void *data) {
    (void)data;
    DBusMessage *msg = native_answer_to(pending, NULL);
    if (msg == NULL) return;
    if (!is_wanted(msg)) leave();
    else if (native_reader == NULL) (void)native_call(dbus_message_new_method_call(BUS, BUS_PATH, BUS, "GetAddress"), address_said, NULL);
    dbus_message_unref(msg);
}

/* Without that service there is no reader either. */
void native_reader_changed(void) {
    const char *of = "org.a11y.Status";
    DBusMessage *msg = dbus_message_new_method_call(BUS, BUS_PATH, "org.freedesktop.DBus.Properties", "GetAll");
    if (msg == NULL) return;
    dbus_message_set_auto_start(msg, FALSE);
    dbus_message_append_args(msg, DBUS_TYPE_STRING, &of, DBUS_TYPE_INVALID);
    (void)native_call(msg, status_said, NULL);
}

void native_reader_start(void) {
    dbus_bus_add_match(native_bus, "type='signal',sender='" BUS "',path='" BUS_PATH "',member='PropertiesChanged'", NULL);
    /* The service does not say what it was started with. */
    dbus_bus_add_match(native_bus, "type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='" BUS "'", NULL);
    native_reader_changed();
}

void native_read_reader(void) {
    if (native_reader == NULL) return;
    bool lives = dbus_connection_read_write(native_reader, 0);
    while (native_reader != NULL && dbus_connection_dispatch(native_reader) == DBUS_DISPATCH_DATA_REMAINS) {}
    if (!lives) leave();
    else dbus_connection_flush(native_reader);
}

#else

int32_t phux_native_has_reader(void) { return 0; }
void phux_native_tell_reader(uint64_t window, const NativeNode *nodes, uint64_t count, const uint8_t *text, uint64_t len) {
    (void)window; (void)nodes; (void)count; (void)text; (void)len;
}
void native_reader_cursor(NativeWindow *w, const UiImeCursor *at) { (void)w; (void)at; }
void native_reader_close(NativeWindow *w) { (void)w; }

#endif
