/* Screen readers. While one runs, the app is on their bus (AT-SPI): it answers there for its windows and says what
 * changed. What the windows hold comes from `phux_native_tell_reader`. See ../app_native.h. */
#include "bus_linux.h"
#include "ui_linux_tap.h"

#include <errno.h> /* program_invocation_short_name */
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef NATIVE_HAS_BUS

#define BUS      "org.a11y.Bus"
#define BUS_PATH "/org/a11y/bus"
#define SPI      "org.a11y.atspi."
#define PATH     "/org/a11y/atspi/accessible/"
#define ROOT     PATH "root"
#define COUNT(list) (sizeof(list) / sizeof(list)[0])

/* The app where `w` is NULL, or a node of a window. The first node is the window itself. */
typedef struct Ref { NativeWindow *w; uint64_t at; } Ref;
typedef struct Rect { int32_t x, y, w, h; } Rect;
typedef DBusMessageIter It;

static DBusConnection *g_reader = NULL;

static const NativeNode *node(Ref r) { return &r.w->nodes[r.at]; }
static const char *said(const NativeWindow *w, uint32_t at) { return at != 0 ? w->said + at : ""; }
static const char *name_of(Ref r) { return r.w == NULL ? program_invocation_short_name : r.at == 0 ? r.w->said : said(r.w, node(r)->name); }
static const char *text_of(Ref r) { return r.w != NULL && node(r)->text != 0 ? said(r.w, node(r)->text) : NULL; }
static bool is(Ref r, int state) { return r.w != NULL && (node(r)->states >> state & 1) != 0; }

/* `near` is where it may stand. -1 when it is not there. */
static int64_t find(const NativeWindow *w, uint64_t id, uint64_t near) {
    if (near < w->count && w->nodes[near].id == id) return (int64_t)near;
    for (uint64_t i = 0; i < w->count; i++) if (w->nodes[i].id == id) return (int64_t)i;
    return -1;
}

/* ---- Text: characters outside, bytes inside ---- */

static bool starts(char byte) { return ((uint8_t)byte & 0xC0) != 0x80; }

static int32_t chars_in(const char *s, size_t bytes) {
    int32_t n = 0;
    for (size_t i = 0; i < bytes; i++) n += starts(s[i]);
    return n;
}

/* Where character `n` starts, or the end. */
static size_t byte_of(const char *s, int32_t n) {
    size_t i = 0;
    while (s[i] != 0 && n > 0) n -= starts(s[++i]);
    return i;
}

static int32_t chars_of_utf16(const char *s, uint32_t units) {
    int32_t n = 0;
    for (uint32_t at = 0; *s != 0 && at < units; s++) {
        if (!starts(*s)) continue;
        at += (uint8_t)*s >= 0xF0 ? 2 : 1;
        n++;
    }
    return n;
}

/* What is selected in a field, the caret last; the end of any other text. */
static void selected(Ref r, int32_t out[2]) {
    const char *text = text_of(r);
    bool field = is(r, NATIVE_IS_EDITABLE) && is(r, NATIVE_IS_FOCUSED);
    for (int i = 0; i < 2; i++) out[i] = field ? chars_of_utf16(text, r.w->selected[i]) : chars_in(text, strlen(text));
}

enum { UNIT_CHAR, UNIT_WORD, UNIT_LINE };

static bool unit_starts(const char *s, size_t i, int unit) {
    if (i == 0) return true;
    if (!starts(s[i]) || unit == UNIT_CHAR) return starts(s[i]);
    if (unit == UNIT_LINE) return s[i - 1] == '\n';
    return strchr(" \t\n", s[i]) == NULL && strchr(" \t\n", s[i - 1]) != NULL;
}

/* ---- Places ---- */

static Rect place_of(Ref r, uint32_t from) {
    enum { SCREEN, WINDOW, PARENT };
    if (r.w == NULL) return (Rect){ 0 };
    const NativeNode *n = node(r), *up = &r.w->nodes[from == PARENT ? n->parent : 0];
    double k = (double)r.w->ui.scale;
    Rect out = { (int32_t)lround((n->x - up->x) * k), (int32_t)lround((n->y - up->y) * k), (int32_t)lround(n->w * k), (int32_t)lround(n->h * k) };
    if (from == SCREEN) native_x11_origin(r.w, &out.x, &out.y);
    return out;
}

static bool has_point(Rect r, int32_t x, int32_t y) { return x >= r.x && y >= r.y && x - r.x < r.w && y - r.y < r.h; }

/* The line of a terminal that byte `at` is in. Of another text there is only the whole. */
static Rect line_place(Ref r, size_t at, uint32_t from) {
    Rect all = place_of(r, from);
    if (node(r)->row <= 0) return all;
    double row = (double)(node(r)->row * r.w->ui.scale);
    int32_t line = 0;
    for (const char *s = text_of(r); at > 0; at--) line += *s++ == '\n';
    return (Rect){ all.x, all.y + (int32_t)lround(line * row), all.w, (int32_t)lround(row) };
}

/* ---- The tree ---- */

/* The child of `r` at `place`; where there are not so many, `*count` says how many. */
static bool child_at(Ref r, int32_t place, Ref *out, int32_t *count) {
    int32_t n = 0;
    for (NativeWindow *w = r.w == NULL ? native_windows : NULL; w != NULL; w = w->next) {
        if (w->count > 0 && n++ == place) { *out = (Ref){ w, 0 }; return true; }
    }
    for (uint64_t i = r.at + 1; r.w != NULL && i < r.w->count; i++) {
        if (r.w->nodes[i].parent == r.at && n++ == place) { *out = (Ref){ r.w, i }; return true; }
    }
    *count = n;
    return false;
}

static Ref parent_of(Ref r) { return r.at == 0 ? (Ref){ 0 } : (Ref){ r.w, node(r)->parent }; }

static int32_t index_of(Ref r) {
    Ref at;
    int32_t none, i = 0;
    while (child_at(parent_of(r), i, &at, &none) && (at.w != r.w || at.at != r.at)) i++;
    return i;
}

static void path_of(Ref r, char out[96]) {
    if (r.w == NULL) strcpy(out, ROOT);
    else snprintf(out, 96, PATH "w%llx/%llx", (unsigned long long)r.w->ui.host, (unsigned long long)node(r)->id);
}

static bool ref_of(const char *path, Ref *out) {
    *out = (Ref){ 0 };
    if (path == NULL || strcmp(path, ROOT) == 0) return path != NULL;
    unsigned long long host = 0, id = 0;
    if (sscanf(path, PATH "w%llx/%llx", &host, &id) != 2) return false;
    NativeWindow *w = native_windows;
    while (w != NULL && w->ui.host != host) w = w->next;
    int64_t at = w != NULL ? find(w, id, 0) : -1;
    if (at >= 0) *out = (Ref){ w, (uint64_t)at };
    return at >= 0;
}

/* ---- Writing ---- */

static void put(It *it, int type, const void *v) { dbus_message_iter_append_basic(it, type, v); }
static void put_int(It *it, int32_t v) { put(it, DBUS_TYPE_INT32, &v); }
static void put_uint(It *it, uint32_t v) { put(it, DBUS_TYPE_UINT32, &v); }
static void put_bool(It *it, bool v) { put(it, DBUS_TYPE_BOOLEAN, &(dbus_bool_t){ v }); }
static void put_said(It *it, const char *text) { native_put_text(it, dbus_validate_utf8(text, NULL) ? text : ""); }

static void put_part(It *it, const char *s, size_t from, size_t to) {
    char *part = strndup(s + from, to > from ? to - from : 0);
    put_said(it, part != NULL ? part : "");
    free(part);
}

static void put_place(It *it, const char *name, const char *path) {
    It pair;
    dbus_message_iter_open_container(it, DBUS_TYPE_STRUCT, NULL, &pair);
    native_put_text(&pair, name);
    put(&pair, DBUS_TYPE_OBJECT_PATH, &path);
    dbus_message_iter_close_container(it, &pair);
}

static void put_ref(It *it, Ref r) {
    char path[96];
    path_of(r, path);
    put_place(it, dbus_bus_get_unique_name(g_reader), path);
}

static void put_none(It *it) { put_place(it, "", "/org/a11y/atspi/null"); }

/* ---- Events ---- */

/* About `child`, or else `text`, or else nothing. */
static void tell(Ref r, const char *kind, const char *what, const char *detail, int32_t a, int32_t b, const char *text, const Ref *child) {
    char path[96], face[64];
    path_of(r, path);
    snprintf(face, sizeof face, SPI "Event.%s", kind);
    DBusMessage *msg = dbus_message_new_signal(path, face, what);
    if (msg == NULL) return;
    It it, any, none;
    dbus_message_iter_init_append(msg, &it);
    native_put_text(&it, detail);
    put_int(&it, a);
    put_int(&it, b);
    dbus_message_iter_open_container(&it, DBUS_TYPE_VARIANT, child != NULL ? "(so)" : text != NULL ? "s" : "i", &any);
    if (child != NULL) put_ref(&any, *child);
    else if (text != NULL) put_said(&any, text);
    else put_int(&any, 0);
    dbus_message_iter_close_container(&it, &any);
    dbus_message_iter_open_container(&it, DBUS_TYPE_ARRAY, "{sv}", &none);
    dbus_message_iter_close_container(&it, &none);
    dbus_connection_send(g_reader, msg, NULL);
    dbus_message_unref(msg);
}

static void tell_child(Ref r, const char *what) { tell(parent_of(r), "Object", "ChildrenChanged", what, index_of(r), 0, NULL, &r); }

static void tell_states(Ref r, uint64_t was) {
    static const struct { int state; const char *name; } STATES[] = {
        { NATIVE_IS_ACTIVE, "active" }, { NATIVE_IS_CHECKED, "checked" }, { NATIVE_IS_ENABLED, "enabled" }, { NATIVE_IS_EXPANDED, "expanded" },
        { NATIVE_IS_SELECTED, "selected" }, { NATIVE_IS_SENSITIVE, "sensitive" }, { NATIVE_IS_MIXED, "indeterminate" },
    };
    uint64_t changed = was ^ node(r)->states;
    if ((changed >> NATIVE_IS_ACTIVE & 1) != 0) tell(r, "Window", is(r, NATIVE_IS_ACTIVE) ? "Activate" : "Deactivate", "", 0, 0, name_of(r), NULL);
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
    int32_t at = chars_in(now, head);
    if (gone != NULL && gone[0] != 0) tell(r, "Object", "TextChanged", "delete", at, chars_in(gone, strlen(gone)), gone, NULL);
    if (come != NULL && come[0] != 0) tell(r, "Object", "TextChanged", "insert", at, chars_in(come, strlen(come)), come, NULL);
    free(gone);
    free(come);
}

static void tell_changed(Ref r, Ref was) {
    const char *before = text_of(was), *text = text_of(r), *about = said(r.w, node(r)->about);
    tell_states(r, node(was)->states);
    if (strcmp(name_of(was), name_of(r)) != 0) tell(r, "Object", "PropertyChange", "accessible-name", 0, 0, name_of(r), NULL);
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
    if (before.w != NULL && find(w, left, before.at) >= 0) tell(before, "Object", "StateChanged", "focused", 0, 0, NULL, NULL);
    if (now.w != NULL) tell(now, "Object", "StateChanged", "focused", 1, 0, NULL, NULL);
}

/* Of what comes or goes with all that is in it, only the outermost is said. */
static void tell_only_in(NativeWindow *w, const NativeWindow *other, const char *what) {
    for (uint64_t i = 0; i < w->count; i++) {
        if (find(other, w->nodes[i].id, i) >= 0) continue;
        if (i == 0 || find(other, w->nodes[w->nodes[i].parent].id, 0) >= 0) tell_child((Ref){ w, i }, what);
    }
}

static void tell_caret(NativeWindow *w) {
    Ref field = focus_of(w);
    int32_t at[2];
    w->caret_moved = false;
    if (!is(field, NATIVE_IS_EDITABLE)) return;
    selected(field, at);
    tell(field, "Object", "TextCaretMoved", "", at[1], 0, NULL, NULL);
}

static void forget(NativeWindow *w) {
    free(w->nodes);
    free(w->said);
    w->nodes = NULL;
    w->said = NULL;
    w->count = w->said_len = 0;
}

int32_t phux_native_has_reader(void) { return g_reader != NULL; }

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
        int64_t before = find(&was, w->nodes[i].id, i);
        if (before >= 0) tell_changed((Ref){ w, i }, (Ref){ &was, (uint64_t)before });
    }
    tell_focus(w, &was);
    forget(&was);
}

void phux_native_tell_reader(uint64_t window, const NativeNode *nodes, uint64_t count, const uint8_t *text, uint64_t len) {
    NativeWindow *w = native_window(window);
    if (w == NULL || g_reader == NULL || count == 0 || len == 0) return;
    bool same = w->count == count && w->said_len == len && memcmp(w->nodes, nodes, count * sizeof *nodes) == 0 && memcmp(w->said, text, len) == 0;
    if (!same) {
        NativeWindow now = { .nodes = malloc(count * sizeof *nodes), .said = malloc(len), .count = count, .said_len = len };
        if (now.nodes == NULL || now.said == NULL) { forget(&now); return; }
        memcpy(now.nodes, nodes, count * sizeof *nodes);
        memcpy(now.said, text, len);
        tell_new(w, &now);
    }
    if (w->caret_moved) tell_caret(w);
    dbus_connection_flush(g_reader);
}

/* Comes before the text that it is in, so it waits for that. */
void native_reader_cursor(NativeWindow *w, const UiImeCursor *at) {
    w->caret_moved |= w->selected[0] != at->sel_start || w->selected[1] != at->sel_end;
    w->selected[0] = at->sel_start;
    w->selected[1] = at->sel_end;
}

void native_reader_close(NativeWindow *w) {
    if (g_reader != NULL && w->count > 0) {
        tell_child((Ref){ w, 0 }, "remove");
        dbus_connection_flush(g_reader);
    }
    forget(w);
}

/* ---- What a reader asks ---- */

typedef struct Call { Ref r; It in, out; bool bad; } Call;

static uint32_t number(Call *c) {
    uint32_t v = 0;
    int type = dbus_message_iter_get_arg_type(&c->in);
    if (type == DBUS_TYPE_INT32 || type == DBUS_TYPE_UINT32) dbus_message_iter_get_basic(&c->in, &v);
    else c->bad = true;
    dbus_message_iter_next(&c->in);
    return v;
}

static void child_at_index(Call *c) {
    Ref child;
    int32_t none;
    if (child_at(c->r, (int32_t)number(c), &child, &none)) put_ref(&c->out, child);
    else put_none(&c->out);
}

static void children(Call *c) {
    It list;
    Ref child;
    int32_t none;
    dbus_message_iter_open_container(&c->out, DBUS_TYPE_ARRAY, "(so)", &list);
    for (int32_t i = 0; child_at(c->r, i, &child, &none); i++) put_ref(&list, child);
    dbus_message_iter_close_container(&c->out, &list);
}

static void index_in_parent(Call *c) { put_int(&c->out, c->r.w != NULL ? index_of(c->r) : -1); }
static void role(Call *c) { put_uint(&c->out, c->r.w != NULL ? node(c->r)->role : 75); } /* an application */

static void put_nothing(Call *c, const char *of) {
    It none;
    dbus_message_iter_open_container(&c->out, DBUS_TYPE_ARRAY, of, &none);
    dbus_message_iter_close_container(&c->out, &none);
}
static void relations(Call *c) { put_nothing(c, "(ua(so))"); }

static void states(Call *c) {
    It list;
    uint64_t set = c->r.w != NULL ? node(c->r)->states : 0;
    dbus_message_iter_open_container(&c->out, DBUS_TYPE_ARRAY, "u", &list);
    put_uint(&list, (uint32_t)set);
    put_uint(&list, (uint32_t)(set >> 32));
    dbus_message_iter_close_container(&c->out, &list);
}

static void attributes(Call *c) {
    static const char *const NAMES[] = { "posinset", "setsize" };
    It dict, entry;
    dbus_message_iter_open_container(&c->out, DBUS_TYPE_ARRAY, "{ss}", &dict);
    for (int i = 0; i < 2 && c->r.w != NULL && node(c->r)->of > 0; i++) {
        char n[16];
        snprintf(n, sizeof n, "%u", i == 0 ? node(c->r)->place : node(c->r)->of);
        dbus_message_iter_open_container(&dict, DBUS_TYPE_DICT_ENTRY, NULL, &entry);
        native_put_text(&entry, NAMES[i]);
        native_put_text(&entry, n);
        dbus_message_iter_close_container(&dict, &entry);
    }
    dbus_message_iter_close_container(&c->out, &dict);
}

static void put_box(Call *c, Rect r) { put_int(&c->out, r.x); put_int(&c->out, r.y); put_int(&c->out, r.w); put_int(&c->out, r.h); }

static void extents(Call *c) {
    It box;
    Rect r = place_of(c->r, number(c));
    dbus_message_iter_open_container(&c->out, DBUS_TYPE_STRUCT, NULL, &box);
    put_int(&box, r.x); put_int(&box, r.y); put_int(&box, r.w); put_int(&box, r.h);
    dbus_message_iter_close_container(&c->out, &box);
}

static void contains(Call *c) {
    int32_t x = (int32_t)number(c), y = (int32_t)number(c);
    put_bool(&c->out, has_point(place_of(c->r, number(c)), x, y));
}

/* The last one that is drawn there is the innermost. */
static void at_point(Call *c) {
    int32_t x = (int32_t)number(c), y = (int32_t)number(c);
    uint32_t from = number(c);
    uint64_t i = c->r.w->count - 1;
    while (i > c->r.at && !has_point(place_of((Ref){ c->r.w, i }, from), x, y)) i--;
    if (has_point(place_of((Ref){ c->r.w, i }, from), x, y)) put_ref(&c->out, (Ref){ c->r.w, i });
    else put_none(&c->out);
}

/* `ui` does it, as if a person had. */
static void act(Call *c, uint64_t what) {
    enum { UI_EV_A11Y_ACTION = 17 };
    uint64_t id = node(c->r)->id;
    bool can = is(c->r, NATIVE_IS_ENABLED) && blood_ui_post_event != NULL;
    put_bool(&c->out, can && blood_ui_post_event(c->r.w->ui.host, UI_EV_A11Y_ACTION, what, (int32_t)(uint32_t)id, (int32_t)(uint32_t)(id >> 32)) != 0);
}
static void press(Call *c) { act(c, 1); }
static void grab_focus(Call *c) { act(c, 2); }
static void action_name(Call *c) { native_put_text(&c->out, "click"); }

static void text(Call *c) {
    const char *s = text_of(c->r);
    int32_t from = (int32_t)number(c), to = (int32_t)number(c);
    put_part(&c->out, s, byte_of(s, from), to < 0 ? strlen(s) : byte_of(s, to));
}

/* The unit around a character, up to where the next one starts. A sentence is a line. */
static void unit_at(Call *c, const int *units, uint32_t most) {
    const char *s = text_of(c->r);
    size_t len = strlen(s), from = byte_of(s, (int32_t)number(c)), to = from < len ? from + 1 : len;
    uint32_t kind = number(c);
    int unit = units[kind < most ? kind : 0];
    while (from > 0 && !unit_starts(s, from, unit)) from--;
    while (to < len && !unit_starts(s, to, unit)) to++;
    put_part(&c->out, s, from, to);
    put_int(&c->out, chars_in(s, from));
    put_int(&c->out, chars_in(s, to));
}
static void string_at(Call *c) { unit_at(c, (const int[]){ UNIT_CHAR, UNIT_WORD, UNIT_LINE, UNIT_LINE, UNIT_LINE }, 5); }
/* As older readers ask. */
static void text_at(Call *c) { unit_at(c, (const int[]){ UNIT_CHAR, UNIT_WORD, UNIT_WORD, UNIT_LINE, UNIT_LINE, UNIT_LINE, UNIT_LINE }, 7); }

static void selections(Call *c) {
    int32_t at[2];
    selected(c->r, at);
    put_int(&c->out, at[0] != at[1]);
}

static void selection(Call *c) {
    int32_t at[2];
    selected(c->r, at);
    put_int(&c->out, at[0]);
    put_int(&c->out, at[1]);
}

static void character_place(Call *c) {
    size_t at = byte_of(text_of(c->r), (int32_t)number(c));
    put_box(c, line_place(c->r, at, number(c)));
}

static void range_place(Call *c) {
    size_t at = byte_of(text_of(c->r), (int32_t)number(c));
    (void)number(c);
    put_box(c, line_place(c->r, at, number(c)));
}

/* Where the line there starts. */
static void character_at_point(Call *c) {
    int32_t x = (int32_t)number(c), y = (int32_t)number(c);
    uint32_t from = number(c);
    const char *s = text_of(c->r), *at = s;
    while (at != NULL && *at != 0 && !has_point(line_place(c->r, (size_t)(at - s), from), x, y)) {
        at = strchr(at, '\n');
        if (at != NULL) at++;
    }
    put_int(&c->out, at != NULL && *at != 0 ? chars_in(s, (size_t)(at - s)) : -1);
}

static void get_name(Ref r, It *it) { put_said(it, name_of(r)); }
static void get_about(Ref r, It *it) { put_said(it, r.w != NULL ? said(r.w, node(r)->about) : ""); }
static void get_actions(Ref r, It *it) { (void)r; put_int(it, 1); }
static void get_length(Ref r, It *it) { put_int(it, chars_in(text_of(r), strlen(text_of(r)))); }

/* Above the app is the desktop, which is the registry's. */
static void get_parent(Ref r, It *it) {
    if (r.w != NULL) put_ref(it, parent_of(r));
    else put_place(it, SPI "Registry", ROOT);
}

static void get_count(Ref r, It *it) {
    Ref none;
    int32_t n = 0;
    (void)child_at(r, INT32_MAX, &none, &n);
    put_int(it, n);
}

static void get_caret(Ref r, It *it) {
    int32_t at[2];
    selected(r, at);
    put_int(it, at[1]);
}

static bool any(Ref r) { (void)r; return true; }
static bool is_window(Ref r) { return r.w != NULL; }
static bool can_press(Ref r) { return r.w != NULL && node(r)->presses != 0; }
static bool has_text(Ref r) { return text_of(r) != NULL; }

static const struct { const char *name; bool (*on)(Ref); } FACES[] = {
    { SPI "Accessible", any }, { SPI "Component", is_window }, { SPI "Action", can_press }, { SPI "Text", has_text },
};

static void faces(Call *c) {
    It list;
    dbus_message_iter_open_container(&c->out, DBUS_TYPE_ARRAY, "s", &list);
    for (size_t i = 0; i < COUNT(FACES); i++) if (FACES[i].on(c->r)) native_put_text(&list, FACES[i].name);
    dbus_message_iter_close_container(&c->out, &list);
}

/* `on` as in FACES. A property has a type and `get`, a call has `run`. */
static const struct { bool (*on)(Ref); const char *name, *type; void (*get)(Ref, It *); void (*run)(Call *); } ALL[] = {
    { any, "Name", "s", get_name, NULL }, { any, "Description", "s", get_about, NULL },
    { any, "Parent", "(so)", get_parent, NULL }, { any, "ChildCount", "i", get_count, NULL },
    { can_press, "NActions", "i", get_actions, NULL }, { has_text, "CharacterCount", "i", get_length, NULL },
    { has_text, "CaretOffset", "i", get_caret, NULL },
    { any, "GetChildAtIndex", NULL, NULL, child_at_index }, { any, "GetChildren", NULL, NULL, children },
    { any, "GetIndexInParent", NULL, NULL, index_in_parent }, { any, "GetRelationSet", NULL, NULL, relations },
    { any, "GetRole", NULL, NULL, role }, { any, "GetState", NULL, NULL, states },
    { any, "GetAttributes", NULL, NULL, attributes }, { any, "GetInterfaces", NULL, NULL, faces },
    { is_window, "Contains", NULL, NULL, contains }, { is_window, "GetAccessibleAtPoint", NULL, NULL, at_point },
    { is_window, "GetExtents", NULL, NULL, extents }, { is_window, "GrabFocus", NULL, NULL, grab_focus },
    { can_press, "GetName", NULL, NULL, action_name }, { can_press, "DoAction", NULL, NULL, press },
    { has_text, "GetText", NULL, NULL, text }, { has_text, "GetStringAtOffset", NULL, NULL, string_at },
    { has_text, "GetTextAtOffset", NULL, NULL, text_at }, { has_text, "GetNSelections", NULL, NULL, selections },
    { has_text, "GetSelection", NULL, NULL, selection }, { has_text, "GetCharacterExtents", NULL, NULL, character_place },
    { has_text, "GetRangeExtents", NULL, NULL, range_place }, { has_text, "GetOffsetAtPoint", NULL, NULL, character_at_point },
};

/* A property's name is unlike any call's, so that one list serves for both. */
static bool answer(Call *c, const char *name, bool property) {
    size_t i = 0;
    while (i < COUNT(ALL) && (strcmp(ALL[i].name, name) != 0 || (ALL[i].get != NULL) != property)) i++;
    if (i == COUNT(ALL) || !ALL[i].on(c->r)) return false;
    if (!property) { ALL[i].run(c); return !c->bad; }
    It value;
    dbus_message_iter_open_container(&c->out, DBUS_TYPE_VARIANT, ALL[i].type, &value);
    ALL[i].get(c->r, &value);
    dbus_message_iter_close_container(&c->out, &value);
    return true;
}

/* All things at once, for a reader that keeps them. With none it asks for each. */
static bool is_all(DBusMessage *msg, Call *c) {
    const char *path = dbus_message_get_path(msg);
    if (path == NULL || strcmp(path, "/org/a11y/atspi/cache") != 0) return false;
    put_nothing(c, "((so)(so)(so)iiassusau)");
    return true;
}

static DBusHandlerResult asked(DBusConnection *bus, DBusMessage *msg, void *data) {
    (void)data;
    if (dbus_message_get_type(msg) != DBUS_MESSAGE_TYPE_METHOD_CALL) return DBUS_HANDLER_RESULT_NOT_YET_HANDLED;
    Call c = { 0 };
    const char *name = dbus_message_get_member(msg), *of;
    bool property = dbus_message_is_method_call(msg, "org.freedesktop.DBus.Properties", "Get");
    DBusMessage *out = dbus_message_new_method_return(msg);
    if (out == NULL) return DBUS_HANDLER_RESULT_NEED_MEMORY;
    dbus_message_iter_init(msg, &c.in);
    dbus_message_iter_init_append(out, &c.out);
    bool ok = is_all(msg, &c) || (ref_of(dbus_message_get_path(msg), &c.r)
        && (!property || dbus_message_get_args(msg, NULL, DBUS_TYPE_STRING, &of, DBUS_TYPE_STRING, &name, DBUS_TYPE_INVALID))
        && answer(&c, name, property));
    if (!ok) {
        dbus_message_unref(out);
        out = dbus_message_new_error(msg, DBUS_ERROR_UNKNOWN_METHOD, "not here");
    }
    if (out == NULL) return DBUS_HANDLER_RESULT_NEED_MEMORY;
    dbus_connection_send(bus, out, NULL);
    dbus_message_unref(out);
    return DBUS_HANDLER_RESULT_HANDLED;
}

/* ---- The bus of the readers ---- */

static void leave(void) {
    if (g_reader == NULL) return;
    dbus_connection_close(g_reader);
    dbus_connection_unref(g_reader);
    g_reader = NULL;
    for (NativeWindow *w = native_windows; w != NULL; w = w->next) forget(w);
}

static void join(const char *address) {
    g_reader = dbus_connection_open_private(address, NULL);
    if (g_reader == NULL) return;
    dbus_connection_set_exit_on_disconnect(g_reader, FALSE);
    int fd = -1;
    DBusMessage *msg = dbus_message_new_method_call(SPI "Registry", ROOT, SPI "Socket", "Embed");
    bool ok = msg != NULL && dbus_bus_register(g_reader, NULL) && dbus_connection_add_filter(g_reader, asked, NULL, NULL)
        && dbus_connection_get_unix_fd(g_reader, &fd);
    if (ok) {
        It it;
        native_watch(fd);
        dbus_message_iter_init_append(msg, &it);
        put_ref(&it, (Ref){ 0 });
        dbus_message_set_no_reply(msg, TRUE);
        dbus_connection_send(g_reader, msg, NULL);
        dbus_connection_flush(g_reader);
    }
    if (msg != NULL) dbus_message_unref(msg);
    if (!ok) leave();
}

static void address_said(DBusPendingCall *pending, void *data) {
    (void)data;
    DBusMessage *msg = native_answer_to(pending, NULL);
    const char *address = NULL;
    if (msg == NULL) return;
    if (g_reader == NULL && dbus_message_get_args(msg, NULL, DBUS_TYPE_STRING, &address, DBUS_TYPE_INVALID)) join(address);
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
    else if (g_reader == NULL) (void)native_call(dbus_message_new_method_call(BUS, BUS_PATH, BUS, "GetAddress"), address_said, NULL);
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
    if (g_reader == NULL) return;
    bool lives = dbus_connection_read_write(g_reader, 0);
    while (g_reader != NULL && dbus_connection_dispatch(g_reader) == DBUS_DISPATCH_DATA_REMAINS) {}
    if (!lives) leave();
    else dbus_connection_flush(g_reader);
}

#else

int32_t phux_native_has_reader(void) { return 0; }
void phux_native_tell_reader(uint64_t window, const NativeNode *nodes, uint64_t count, const uint8_t *text, uint64_t len) {
    (void)window; (void)nodes; (void)count; (void)text; (void)len;
}
void native_reader_cursor(NativeWindow *w, const UiImeCursor *at) { (void)w; (void)at; }
void native_reader_close(NativeWindow *w) { (void)w; }

#endif
