/* What a screen reader asks, on its bus. See reader_linux.h. */
#include "reader_linux.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef NATIVE_HAS_BUS

#define SPI "org.a11y.atspi."
#define COUNT(list) (sizeof(list) / sizeof(list)[0])
typedef DBusMessageIter It;

static void put_uint(It *it, uint32_t v) { reader_put(it, DBUS_TYPE_UINT32, &v); }
static void put_bool(It *it, bool v) { reader_put(it, DBUS_TYPE_BOOLEAN, &(dbus_bool_t){ v }); }
static void put_none(It *it) { reader_put_place(it, "", "/org/a11y/atspi/null"); }

static void put_part(It *it, const char *s, size_t from, size_t to) {
    char *part = strndup(s + from, to > from ? to - from : 0);
    reader_put_said(it, part != NULL ? part : "");
    free(part);
}

static bool has_point(Rect r, int32_t x, int32_t y) { return x >= r.x && y >= r.y && x - r.x < r.w && y - r.y < r.h; }

enum { UNIT_CHAR, UNIT_WORD, UNIT_LINE };

static bool unit_starts(const char *s, size_t i, int unit) {
    if (i == 0) return true;
    if (!starts(s[i]) || unit == UNIT_CHAR) return starts(s[i]);
    if (unit == UNIT_LINE) return s[i - 1] == '\n';
    return strchr(" \t\n", s[i]) == NULL && strchr(" \t\n", s[i - 1]) != NULL;
}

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
    if (reader_child(c->r, (int32_t)number(c), &child, &none)) reader_put_ref(&c->out, child);
    else put_none(&c->out);
}

static void children(Call *c) {
    It list;
    Ref child;
    int32_t none;
    dbus_message_iter_open_container(&c->out, DBUS_TYPE_ARRAY, "(so)", &list);
    for (int32_t i = 0; reader_child(c->r, i, &child, &none); i++) reader_put_ref(&list, child);
    dbus_message_iter_close_container(&c->out, &list);
}

static void index_in_parent(Call *c) { reader_put_int(&c->out, c->r.w != NULL ? reader_index(c->r) : -1); }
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

static void put_box(Call *c, Rect r) { reader_put_int(&c->out, r.x); reader_put_int(&c->out, r.y); reader_put_int(&c->out, r.w); reader_put_int(&c->out, r.h); }

static void extents(Call *c) {
    It box;
    Rect r = reader_place(c->r, number(c));
    dbus_message_iter_open_container(&c->out, DBUS_TYPE_STRUCT, NULL, &box);
    reader_put_int(&box, r.x); reader_put_int(&box, r.y); reader_put_int(&box, r.w); reader_put_int(&box, r.h);
    dbus_message_iter_close_container(&c->out, &box);
}

static void contains(Call *c) {
    int32_t x = (int32_t)number(c), y = (int32_t)number(c);
    put_bool(&c->out, has_point(reader_place(c->r, number(c)), x, y));
}

/* The last one that is drawn there is the innermost. */
static void at_point(Call *c) {
    int32_t x = (int32_t)number(c), y = (int32_t)number(c);
    uint32_t from = number(c);
    uint64_t i = c->r.w->count - 1;
    while (i > c->r.at && !has_point(reader_place((Ref){ c->r.w, i }, from), x, y)) i--;
    if (has_point(reader_place((Ref){ c->r.w, i }, from), x, y)) reader_put_ref(&c->out, (Ref){ c->r.w, i });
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
    const char *s = reader_text(c->r);
    int32_t from = (int32_t)number(c), to = (int32_t)number(c);
    put_part(&c->out, s, reader_byte(s, from), to < 0 ? strlen(s) : reader_byte(s, to));
}

/* The unit around a character, up to where the next one starts. A sentence is a line. */
static void unit_at(Call *c, const int *units, uint32_t most) {
    const char *s = reader_text(c->r);
    size_t len = strlen(s), from = reader_byte(s, (int32_t)number(c)), to = from < len ? from + 1 : len;
    uint32_t kind = number(c);
    int unit = units[kind < most ? kind : 0];
    while (from > 0 && !unit_starts(s, from, unit)) from--;
    while (to < len && !unit_starts(s, to, unit)) to++;
    put_part(&c->out, s, from, to);
    reader_put_int(&c->out, reader_chars(s, from));
    reader_put_int(&c->out, reader_chars(s, to));
}
static void string_at(Call *c) { unit_at(c, (const int[]){ UNIT_CHAR, UNIT_WORD, UNIT_LINE, UNIT_LINE, UNIT_LINE }, 5); }
/* As older readers ask. */
static void text_at(Call *c) { unit_at(c, (const int[]){ UNIT_CHAR, UNIT_WORD, UNIT_WORD, UNIT_LINE, UNIT_LINE, UNIT_LINE, UNIT_LINE }, 7); }

static void selections(Call *c) {
    int32_t at[2];
    reader_selected(c->r, at);
    reader_put_int(&c->out, at[0] != at[1]);
}

static void selection(Call *c) {
    int32_t at[2];
    reader_selected(c->r, at);
    reader_put_int(&c->out, at[0]);
    reader_put_int(&c->out, at[1]);
}

static void character_place(Call *c) {
    size_t at = reader_byte(reader_text(c->r), (int32_t)number(c));
    put_box(c, reader_line_place(c->r, at, number(c)));
}

static void range_place(Call *c) {
    size_t at = reader_byte(reader_text(c->r), (int32_t)number(c));
    (void)number(c);
    put_box(c, reader_line_place(c->r, at, number(c)));
}

/* Where the line there starts. */
static void character_at_point(Call *c) {
    int32_t x = (int32_t)number(c), y = (int32_t)number(c);
    uint32_t from = number(c);
    const char *s = reader_text(c->r), *at = s;
    while (at != NULL && *at != 0 && !has_point(reader_line_place(c->r, (size_t)(at - s), from), x, y)) {
        at = strchr(at, '\n');
        if (at != NULL) at++;
    }
    reader_put_int(&c->out, at != NULL && *at != 0 ? reader_chars(s, (size_t)(at - s)) : -1);
}

static void get_name(Ref r, It *it) { reader_put_said(it, reader_name(r)); }
static void get_about(Ref r, It *it) { reader_put_said(it, r.w != NULL ? said(r.w, node(r)->about) : ""); }
static void get_actions(Ref r, It *it) { (void)r; reader_put_int(it, 1); }
static void get_length(Ref r, It *it) { reader_put_int(it, reader_chars(reader_text(r), strlen(reader_text(r)))); }

/* Above the app is the desktop, which is the registry's. */
static void get_parent(Ref r, It *it) {
    if (r.w != NULL) reader_put_ref(it, reader_parent(r));
    else reader_put_place(it, SPI "Registry", READER_ROOT);
}

static void get_count(Ref r, It *it) {
    Ref none;
    int32_t n = 0;
    (void)reader_child(r, INT32_MAX, &none, &n);
    reader_put_int(it, n);
}

static void get_caret(Ref r, It *it) {
    int32_t at[2];
    reader_selected(r, at);
    reader_put_int(it, at[1]);
}

static bool any(Ref r) { (void)r; return true; }
static bool is_window(Ref r) { return r.w != NULL; }
static bool can_press(Ref r) { return r.w != NULL && node(r)->presses != 0; }
static bool has_text(Ref r) { return reader_text(r) != NULL; }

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

DBusHandlerResult reader_asked(DBusConnection *bus, DBusMessage *msg, void *data) {
    (void)data;
    if (dbus_message_get_type(msg) != DBUS_MESSAGE_TYPE_METHOD_CALL) return DBUS_HANDLER_RESULT_NOT_YET_HANDLED;
    Call c = { 0 };
    const char *name = dbus_message_get_member(msg), *of;
    bool property = dbus_message_is_method_call(msg, "org.freedesktop.DBus.Properties", "Get");
    DBusMessage *out = dbus_message_new_method_return(msg);
    if (out == NULL) return DBUS_HANDLER_RESULT_NEED_MEMORY;
    dbus_message_iter_init(msg, &c.in);
    dbus_message_iter_init_append(out, &c.out);
    bool ok = is_all(msg, &c) || (reader_ref(dbus_message_get_path(msg), &c.r)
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

#endif
