/* On X11: the picture on the clipboard, what was selected last, and keys that work in every program. */
#define _GNU_SOURCE
#include "x11_linux.h"
#include "app_native.h"
#include "events_linux.h"

#ifdef NATIVE_HAS_X11
#include <poll.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <xkbcommon/xkbcommon.h>

NATIVE_LIBRARY("xcb");
NATIVE_LIBRARY("xkbcommon");

xcb_connection_t *native_x11;
xcb_atom_t native_atoms[A_COUNT];
/* A window that is never shown. It asks for selections and owns ours. */
static xcb_window_t g_me, g_root;
static struct { uint8_t *text; size_t len; } g_own;

static void hear(const xcb_generic_event_t *ev);

bool native_x11_open(void) {
    static bool tried;
    if (tried) return native_x11 != NULL;
    tried = true;
    xcb_connection_t *x = xcb_connect(NULL, NULL);
    if (xcb_connection_has_error(x)) { xcb_disconnect(x); return false; }
#define TEXT(name, text) text,
    static const char *const texts[] = { NATIVE_ATOMS(TEXT) };
    xcb_intern_atom_cookie_t asked[A_COUNT];
    for (size_t i = 0; i < A_COUNT; i++) asked[i] = xcb_intern_atom(x, 0, (uint16_t)strlen(texts[i]), texts[i]);
    for (size_t i = 0; i < A_COUNT; i++) {
        xcb_intern_atom_reply_t *r = xcb_intern_atom_reply(x, asked[i], NULL);
        native_atoms[i] = r != NULL ? r->atom : XCB_ATOM_NONE;
        free(r);
    }
    g_root = xcb_setup_roots_iterator(xcb_get_setup(x)).data->root;
    g_me = xcb_generate_id(x);
    uint32_t events = XCB_EVENT_MASK_PROPERTY_CHANGE;
    xcb_create_window(x, 0, g_me, g_root, 0, 0, 1, 1, 0, XCB_WINDOW_CLASS_INPUT_ONLY, XCB_COPY_FROM_PARENT, XCB_CW_EVENT_MASK, &events);
    xcb_flush(x);
    native_x11 = x;
    native_watch(xcb_get_file_descriptor(x));
    return true;
}

void native_read_x11(void) {
    xcb_generic_event_t *ev;
    while (native_x11 != NULL && (ev = xcb_poll_for_event(native_x11)) != NULL) {
        hear(ev);
        free(ev);
    }
}

/* ---- What other programs have ---- */

static int64_t now_ms(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (int64_t)t.tv_sec * 1000 + t.tv_nsec / 1000000;
}

/* The next event of this kind about our window, for the caller to free. Others are heard meanwhile. */
static xcb_generic_event_t *await(uint8_t kind, int64_t until) {
    for (;;) {
        xcb_generic_event_t *ev = xcb_poll_for_event(native_x11);
        if (ev != NULL && (ev->response_type & 0x7F) == kind) return ev;
        if (ev != NULL) hear(ev);
        else {
            int64_t left = until - now_ms();
            struct pollfd ready = { .fd = xcb_get_file_descriptor(native_x11), .events = POLLIN };
            if (left <= 0 || xcb_connection_has_error(native_x11) || poll(&ready, 1, (int)left) == 0) return NULL;
        }
        free(ev);
    }
}

/* Moves what is in our property to the end of `bytes`. Answers how much that was, or -1. */
static int64_t take_property(uint8_t **bytes, size_t len, size_t most, bool *in_pieces) {
    xcb_get_property_reply_t *r = xcb_get_property_reply(
        native_x11, xcb_get_property(native_x11, 1, g_me, native_atoms[A_OURS], XCB_GET_PROPERTY_TYPE_ANY, 0, (uint32_t)(most / 4)), NULL);
    if (r == NULL) return -1;
    *in_pieces = r->type == native_atoms[A_INCR];
    size_t n = *in_pieces ? 0 : (size_t)xcb_get_property_value_length(r);
    uint8_t *more = r->bytes_after == 0 && len + n <= most ? realloc(*bytes, len + n + 1) : NULL;
    if (more != NULL) {
        memcpy(more + len, xcb_get_property_value(r), n);
        more[len + n] = 0;
        *bytes = more;
    }
    free(r);
    return more != NULL ? (int64_t)n : -1;
}

static bool next_piece(int64_t until) {
    for (;;) {
        xcb_property_notify_event_t *ev = (void *)await(XCB_PROPERTY_NOTIFY, until);
        if (ev == NULL) return false;
        bool new = ev->atom == native_atoms[A_OURS] && ev->state == XCB_PROPERTY_NEW_VALUE;
        free(ev);
        if (new) return true;
    }
}

uint8_t *native_x11_fetch(xcb_atom_t selection, xcb_atom_t target, xcb_timestamp_t time, size_t *len) {
    bool png = target == native_atoms[A_PNG], in_pieces = false;
    int64_t idle = png ? NATIVE_PNG_IDLE_MS : NATIVE_TEXT_IDLE_MS, end = now_ms() + NATIVE_MOST_MS;
    size_t most = png ? NATIVE_PNG_MOST : NATIVE_TEXT_MOST;
    xcb_delete_property(native_x11, g_me, native_atoms[A_OURS]);
    xcb_convert_selection(native_x11, g_me, selection, target, native_atoms[A_OURS], time);
    xcb_flush(native_x11);
    xcb_selection_notify_event_t *said = (void *)await(XCB_SELECTION_NOTIFY, now_ms() + idle);
    bool has = said != NULL && said->property != XCB_ATOM_NONE;
    free(said);
    uint8_t *bytes = NULL;
    int64_t n = has ? take_property(&bytes, 0, most, &in_pieces) : -1;
    *len = n > 0 ? (size_t)n : 0;
    if (in_pieces && n == 0) {
        bool one;
        /* The property was there before; the first new value is the first piece. An empty one is the end. */
        while ((n = next_piece(now_ms() + idle < end ? now_ms() + idle : end) ? take_property(&bytes, *len, most, &one) : -1) > 0) *len += (size_t)n;
    }
    if (n >= 0 && *len > 0) return bytes;
    free(bytes);
    return NULL;
}

/* Who owns `selection`; 0 for nobody, and for a window of this app, which cannot answer while it waits. */
static xcb_window_t owner_of(xcb_atom_t selection) {
    if (!native_x11_open()) return 0;
    xcb_get_selection_owner_reply_t *r = xcb_get_selection_owner_reply(native_x11, xcb_get_selection_owner(native_x11, selection), NULL);
    xcb_window_t owner = r != NULL ? r->owner : 0;
    free(r);
    if (owner == 0) return 0;
    xcb_get_property_reply_t *pid = xcb_get_property_reply(
        native_x11, xcb_get_property(native_x11, 0, owner, native_atoms[A_PID], XCB_ATOM_CARDINAL, 0, 1), NULL);
    if (pid != NULL && xcb_get_property_value_length(pid) == 4 && *(uint32_t *)xcb_get_property_value(pid) == (uint32_t)getpid()) owner = 0;
    free(pid);
    return owner;
}

uint8_t *native_x11_png(size_t *len) {
    xcb_atom_t clipboard = native_x11_open() ? native_atoms[A_CLIPBOARD] : 0;
    return owner_of(clipboard) != 0 ? native_x11_fetch(clipboard, native_atoms[A_PNG], XCB_CURRENT_TIME, len) : NULL;
}

/* ---- What was selected last ---- */

uint8_t *native_x11_selected(size_t *len) {
    xcb_window_t owner = owner_of(XCB_ATOM_PRIMARY);
    if (owner == 0) return NULL;
    if (owner == g_me) {
        uint8_t *copy = g_own.text != NULL ? malloc(g_own.len) : NULL;
        if (copy != NULL) memcpy(copy, g_own.text, *len = g_own.len);
        return copy;
    }
    uint8_t *text = native_x11_fetch(XCB_ATOM_PRIMARY, native_atoms[A_UTF8], XCB_CURRENT_TIME, len);
    return text != NULL ? text : native_x11_fetch(XCB_ATOM_PRIMARY, XCB_ATOM_STRING, XCB_CURRENT_TIME, len);
}

void native_x11_select(const uint8_t *text, size_t len) {
    /* What is more than one request holds would have to go in pieces. */
    if (!native_x11_open() || len > (size_t)xcb_get_maximum_request_length(native_x11) * 4 - 64) return;
    uint8_t *copy = malloc(len);
    if (copy == NULL) return;
    free(g_own.text);
    g_own.text = memcpy(copy, text, len);
    g_own.len = len;
    xcb_set_selection_owner(native_x11, g_me, XCB_ATOM_PRIMARY, XCB_CURRENT_TIME);
    xcb_flush(native_x11);
}

static void answer(const xcb_selection_request_event_t *ask) {
    const xcb_atom_t types[] = { native_atoms[A_TARGETS], native_atoms[A_UTF8], native_atoms[A_UTF8_MIME], native_atoms[A_PLAIN], XCB_ATOM_STRING };
    xcb_atom_t to = ask->property != XCB_ATOM_NONE ? ask->property : ask->target;
    bool known = false;
    for (size_t i = 1; i < sizeof types / sizeof *types; i++) known |= ask->target == types[i];
    known &= g_own.text != NULL;
    if (ask->target == types[0]) {
        xcb_change_property(native_x11, XCB_PROP_MODE_REPLACE, ask->requestor, to, XCB_ATOM_ATOM, 32, sizeof types / sizeof *types, types);
    } else if (known) {
        xcb_change_property(native_x11, XCB_PROP_MODE_REPLACE, ask->requestor, to, ask->target, 8, (uint32_t)g_own.len, g_own.text);
    } else to = XCB_ATOM_NONE;
    xcb_selection_notify_event_t said = {
        .response_type = XCB_SELECTION_NOTIFY, .time = ask->time, .requestor = ask->requestor,
        .selection = ask->selection, .target = ask->target, .property = to,
    };
    xcb_send_event(native_x11, 0, ask->requestor, 0, (const char *)&said);
    xcb_flush(native_x11);
}

/* ---- A key that works in every program ---- */

/* `key` is a character, or one of `ui`'s codes. `place` is 0 while no key is held for the app. */
static struct { uint32_t key; uint16_t held; xcb_keycode_t place; uint16_t locks[4]; char command[64]; xcb_timestamp_t released; } g_key;

static uint32_t code_of(xcb_keysym_t sym) {
    static const struct { xcb_keysym_t sym; uint32_t code; } named[] = {
        { XKB_KEY_Up, 0xF700 }, { XKB_KEY_Down, 0xF701 }, { XKB_KEY_Left, 0xF702 }, { XKB_KEY_Right, 0xF703 }, { XKB_KEY_Delete, 0xF728 },
        { XKB_KEY_Home, 0xF729 }, { XKB_KEY_End, 0xF72B }, { XKB_KEY_Page_Up, 0xF72C }, { XKB_KEY_Page_Down, 0xF72D }, { XKB_KEY_BackSpace, 127 },
    };
    if (sym >= XKB_KEY_F1 && sym <= XKB_KEY_F12) return 0xF704 + sym - XKB_KEY_F1;
    for (size_t i = 0; i < sizeof named / sizeof *named; i++) if (named[i].sym == sym) return named[i].code;
    return xkb_keysym_to_utf32(sym);
}

/* Where an American keyboard has a character. X11 counts from 8. */
static xcb_keycode_t usual_place(uint32_t key) {
    static const struct { uint8_t first; const char *keys; } rows[] = {
        { 10, "1234567890-=" }, { 24, "qwertyuiop[]" }, { 38, "asdfghjkl;'`" }, { 51, "\\zxcvbnm,./" },
    };
    for (size_t i = 0; key > 32 && key < 127 && i < sizeof rows / sizeof *rows; i++) {
        const char *at = strchr(rows[i].keys, (int)key);
        if (at != NULL) return (xcb_keycode_t)(rows[i].first + (at - rows[i].keys));
    }
    return 0;
}

/* The key that gives this code without Shift, first in the first layout. Where none does, as with '`' on a German
 * keyboard, the one that is in its place. Notes too which modifier NumLock is. */
static xcb_keycode_t place_of(uint32_t key, uint16_t *num_lock) {
    const xcb_setup_t *has = xcb_get_setup(native_x11);
    uint8_t first = has->min_keycode, count = (uint8_t)(has->max_keycode - first + 1);
    xcb_get_keyboard_mapping_reply_t *map = xcb_get_keyboard_mapping_reply(native_x11, xcb_get_keyboard_mapping(native_x11, first, count), NULL);
    xcb_get_modifier_mapping_reply_t *mods = xcb_get_modifier_mapping_reply(native_x11, xcb_get_modifier_mapping(native_x11), NULL);
    xcb_keycode_t found = 0;
    *num_lock = 0;
    if (map != NULL && mods != NULL) {
        const xcb_keysym_t *syms = xcb_get_keyboard_mapping_keysyms(map);
        const xcb_keycode_t *held = xcb_get_modifier_mapping_keycodes(mods);
        unsigned per = map->keysyms_per_keycode;
        /* Two for each layout: without and with Shift. */
        for (unsigned layout = 0; layout < per && layout < 4 && found == 0; layout += 2) {
            for (unsigned i = 0; i < count && found == 0; i++) if (code_of(syms[i * per + layout]) == key) found = (xcb_keycode_t)(first + i);
        }
        for (unsigned i = 0; i < 8u * mods->keycodes_per_modifier; i++) {
            if (held[i] >= first && syms[(held[i] - first) * per] == XKB_KEY_Num_Lock) *num_lock = (uint16_t)(1u << (i / mods->keycodes_per_modifier));
        }
    }
    free(map);
    free(mods);
    return found != 0 ? found : usual_place(key);
}

static void let_go(void) {
    for (size_t i = 0; i < 4 && g_key.place != 0; i++) xcb_ungrab_key(native_x11, g_key.place, g_root, g_key.held | g_key.locks[i]);
    g_key.place = 0;
    xcb_flush(native_x11);
}

/* False when the keyboard has no such key, or another program has it. */
static bool hold(void) {
    uint16_t num_lock;
    xcb_void_cookie_t asked[4];
    bool ok = true;
    if ((g_key.place = place_of(g_key.key, &num_lock)) == 0) return false;
    for (size_t i = 0; i < 4; i++) {
        /* A grab is for one exact state, so Caps Lock and NumLock need theirs. */
        g_key.locks[i] = (uint16_t)((i & 1 ? XCB_MOD_MASK_LOCK : 0) | (i & 2 ? num_lock : 0));
        asked[i] = xcb_grab_key_checked(native_x11, 0, g_root, g_key.held | g_key.locks[i], g_key.place, XCB_GRAB_MODE_ASYNC, XCB_GRAB_MODE_ASYNC);
    }
    for (size_t i = 0; i < 4; i++) {
        xcb_generic_error_t *refused = xcb_request_check(native_x11, asked[i]);
        ok &= refused == NULL;
        free(refused);
    }
    if (!ok) let_go();
    return ok;
}

int32_t phux_native_hold_key(uint32_t key, uint32_t mods, const uint8_t *command, uint64_t len) {
    const char *wayland = getenv("WAYLAND_DISPLAY");
    if ((wayland != NULL && wayland[0] != 0) || !native_x11_open()) return NATIVE_ERR_UNSUPPORTED;
    let_go();
    if (key == 0) return NATIVE_OK;
    if (len >= sizeof g_key.command) return NATIVE_ERR_INVALID_ARG;
    memset(&g_key, 0, sizeof g_key);
    memcpy(g_key.command, command, len);
    g_key.key = key;
    g_key.held = (uint16_t)((mods & 1 ? XCB_MOD_MASK_CONTROL : 0) | (mods & 2 ? XCB_MOD_MASK_SHIFT : 0) | (mods & 4 ? XCB_MOD_MASK_1 : 0) | (mods & 8 ? XCB_MOD_MASK_4 : 0));
    return hold() ? NATIVE_OK : NATIVE_ERR_FAILED;
}

static void hear(const xcb_generic_event_t *ev) {
    const xcb_key_press_event_t *key = (const void *)ev;
    switch (ev->response_type & 0x7F) {
        case XCB_SELECTION_REQUEST: answer((const void *)ev); break;
        case XCB_SELECTION_CLEAR:
            free(g_own.text);
            g_own.text = NULL;
            break;
        /* A key that is held down is released and pressed in the same moment, and counts once. */
        case XCB_KEY_RELEASE: g_key.released = key->time; break;
        case XCB_KEY_PRESS:
            if (key->detail == g_key.place && key->time != g_key.released) native_push_event('m', (const char *[]){ g_key.command }, 1);
            break;
        case XCB_MAPPING_NOTIFY:
            if (g_key.place != 0) { let_go(); (void)hold(); }
            break;
        default: break;
    }
}

void native_x11_origin(const NativeWindow *w, int32_t *x, int32_t *y) {
    if (w->ui.window == 0 || !native_x11_open()) return;
    xcb_translate_coordinates_reply_t *r = xcb_translate_coordinates_reply(native_x11, xcb_translate_coordinates(
        native_x11, w->ui.window, xcb_setup_roots_iterator(xcb_get_setup(native_x11)).data->root, 0, 0), NULL);
    if (r == NULL) return;
    *x += r->dst_x;
    *y += r->dst_y;
    free(r);
}
#else
void native_x11_origin(const NativeWindow *w, int32_t *x, int32_t *y) { (void)w; (void)x; (void)y; }
void native_read_x11(void) {}
uint8_t *native_x11_png(size_t *len) { (void)len; return NULL; }
uint8_t *native_x11_selected(size_t *len) { (void)len; return NULL; }
void native_x11_select(const uint8_t *text, size_t len) { (void)text; (void)len; }
int32_t phux_native_hold_key(uint32_t key, uint32_t mods, const uint8_t *command, uint64_t len) {
    (void)key; (void)mods; (void)command; (void)len;
    return NATIVE_ERR_UNSUPPORTED;
}
#endif
