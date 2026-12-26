/* Input methods on X11 (XIM), for the one that XMODIFIERS names. The library is opened when it is first wanted, so
 * that the app also starts where it is missing. */
#define _GNU_SOURCE
#include "x11_linux.h"

#if defined(NATIVE_HAS_X11) && __has_include(<xcb-imdkit/imclient.h>)
#include <dlfcn.h>
#include <math.h>
#include <stdlib.h>
#include <string.h>
#include <xcb-imdkit/encoding.h>
#include <xcb-imdkit/imclient.h>

#define CALLS(X) X(xcb_xim_create) X(xcb_xim_destroy) X(xcb_xim_open) X(xcb_xim_close) X(xcb_xim_filter_event) \
    X(xcb_xim_set_im_callback) X(xcb_xim_set_use_utf8_string) X(xcb_xim_set_use_compound_text) \
    X(xcb_xim_get_encoding) X(xcb_xim_create_ic) X(xcb_xim_set_ic_values) X(xcb_xim_create_nested_list) \
    X(xcb_xim_set_ic_focus) X(xcb_xim_unset_ic_focus) X(xcb_xim_forward_event) X(xcb_xim_reset_ic) \
    X(xcb_compound_text_init) X(xcb_compound_text_to_utf8)
#define FIELD(name) typeof(name) *name;
static struct { CALLS(FIELD) } g_x;

typedef struct NativeXim {
    xcb_xim_t *im;
    xcb_xic_t ic;          /* 0 while no input method listens */
    bool has_keyboard;     /* the window */
    bool listens;          /* the input method, to its keys */
    uint32_t wants;        /* the event mask of the keys it is sent */
    UiImeCursor at;
    char text[1024];       /* being composed */
    size_t len;
} NativeXim;

static bool load(void) {
    static bool tried, loaded;
    if (tried) return loaded;
    tried = true;
    void *lib = dlopen("libxcb-imdkit.so.1", RTLD_NOW | RTLD_LOCAL);
    if (lib == NULL) return false;
#define LOAD(name) if ((g_x.name = (typeof(name) *)dlsym(lib, #name)) == NULL) return false;
    CALLS(LOAD)
    g_x.xcb_compound_text_init();
    return loaded = true;
}

/* ---- What it says ---- */

/* Its text as UTF-8, for the caller to free. */
static char *utf8_of(xcb_xim_t *im, const char *text, uint32_t len) {
    if (g_x.xcb_xim_get_encoding(im) == XCB_XIM_COMPOUND_TEXT) return g_x.xcb_compound_text_to_utf8(text, len, NULL);
    return strndup(text, len);
}

static void on_mask(xcb_xim_t *im, xcb_xic_t ic, uint32_t forward, uint32_t synchronous, void *w) {
    (void)im; (void)ic;
    ((NativeWindow *)w)->xim->wants = forward | synchronous;
}

/* A key that it has no use for goes to the window again, and `native_xim_event` lets it pass. */
static void on_forwarded(xcb_xim_t *im, xcb_xic_t ic, xcb_key_press_event_t *key, void *data) {
    (void)im; (void)ic;
    const NativeWindow *w = data;
    if ((key->response_type & 0x7F) != XCB_KEY_PRESS) return;
    key->response_type = XCB_KEY_PRESS;
    xcb_send_event(w->ui.display, 0, w->ui.window, 0, (const char *)key);
    xcb_flush(w->ui.display);
}

static void on_commit(xcb_xim_t *im, xcb_xic_t ic, uint32_t flag, char *said, uint32_t len, uint32_t *syms, size_t n, void *w) {
    (void)ic; (void)flag; (void)syms; (void)n;
    char *text = len > 0 ? utf8_of(im, said, len) : NULL;
    if (text != NULL) blood_linux_ime(((NativeWindow *)w)->ui.host, NULL, 0, text);
    free(text);
}

/* How many bytes the first `chars` characters take. */
static size_t bytes_of(const char *text, size_t len, uint32_t chars) {
    size_t at = 0;
    for (; at < len && chars > 0; chars--) {
        at++;
        while (at < len && ((uint8_t)text[at] & 0xC0) == 0x80) at++;
    }
    return at;
}

/* Puts `add` in the place of `count` characters from character `first` on. What has no room changes nothing. */
static void splice(NativeXim *x, uint32_t first, uint32_t count, const char *add) {
    size_t from = bytes_of(x->text, x->len, first), to = from + bytes_of(x->text + from, x->len - from, count), added = strlen(add);
    if (x->len - (to - from) + added >= sizeof x->text) return;
    memmove(x->text + from + added, x->text + to, x->len - to + 1);
    memcpy(x->text + from, add, added);
    x->len += added - (to - from);
}

static void on_draw(xcb_xim_t *im, xcb_xic_t ic, xcb_im_preedit_draw_fr_t *said, void *data) {
    (void)ic;
    const NativeWindow *w = data;
    NativeXim *x = w->xim;
    bool none = (said->status & 1) != 0;
    char *text = none ? NULL : utf8_of(im, (const char *)said->preedit_string, said->length_of_preedit_string);
    splice(x, said->chg_first, said->chg_length, text != NULL ? text : "");
    free(text);
    blood_linux_ime(w->ui.host, x->text, (int32_t)bytes_of(x->text, x->len, said->caret), NULL);
}

static void clear(const NativeWindow *w) {
    NativeXim *x = w->xim;
    if (x->len > 0) blood_linux_ime(w->ui.host, "", 0, NULL);
    x->len = 0;
    x->text[0] = 0;
}

static void on_drawn(xcb_xim_t *im, xcb_xic_t ic, void *w) { (void)im; (void)ic; clear(w); }

static void on_gone(xcb_xim_t *im, void *data) {
    (void)im;
    const NativeWindow *w = data;
    w->xim->ic = 0;
    w->xim->listens = false;
    clear(w);
}

/* ---- What it is told ---- */

static xcb_xim_nested_list spot_of(const NativeWindow *w) {
    const UiImeCursor *at = &w->xim->at;
    xcb_point_t spot = { .x = (int16_t)lroundf(at->x * w->ui.scale), .y = (int16_t)lroundf((at->y + at->h) * w->ui.scale) };
    return g_x.xcb_xim_create_nested_list(w->xim->im, XCB_XIM_XNSpotLocation, &spot, NULL);
}

/* Where text goes, and whether any does. */
static void tell(const NativeWindow *w) {
    NativeXim *x = w->xim;
    bool on = x->at.active != 0 && x->has_keyboard;
    if (x->ic == 0 || (!on && !x->listens)) return;
    if (on) {
        xcb_xim_nested_list spot = spot_of(w);
        g_x.xcb_xim_set_ic_values(x->im, x->ic, NULL, NULL, XCB_XIM_XNPreeditAttributes, &spot, NULL);
        free(spot.data);
        if (!x->listens) g_x.xcb_xim_set_ic_focus(x->im, x->ic);
    } else {
        g_x.xcb_xim_reset_ic(x->im, x->ic, NULL, NULL);
        g_x.xcb_xim_unset_ic_focus(x->im, x->ic);
        clear(w);
    }
    x->listens = on;
    xcb_flush(w->ui.display);
}

static void on_created(xcb_xim_t *im, xcb_xic_t ic, void *data) {
    (void)im;
    const NativeWindow *w = data;
    w->xim->ic = ic;
    tell(w);
}

static void on_opened(xcb_xim_t *im, void *data) {
    NativeWindow *w = data;
    uint32_t style = XCB_IM_PreeditCallbacks | XCB_IM_StatusNothing;
    xcb_xim_nested_list spot = spot_of(w);
    w->xim->wants = XCB_EVENT_MASK_KEY_PRESS;
    g_x.xcb_xim_create_ic(im, on_created, w, XCB_XIM_XNInputStyle, &style, XCB_XIM_XNClientWindow, &w->ui.window,
                          XCB_XIM_XNFocusWindow, &w->ui.window, XCB_XIM_XNPreeditAttributes, &spot, NULL);
    free(spot.data);
}

/* It finds an input method that starts later too. */
static void open_xim(NativeWindow *w) {
    static const xcb_xim_im_callback calls = {
        .set_event_mask = on_mask, .forward_event = on_forwarded, .commit_string = on_commit,
        .preedit_draw = on_draw, .preedit_done = on_drawn, .disconnected = on_gone,
    };
    const char *name = getenv("XMODIFIERS");
    if (name == NULL || strstr(name, "@im=") == NULL || strstr(name, "@im=none") != NULL || !load()) return;
    xcb_xim_t *im = g_x.xcb_xim_create(w->ui.display, 0, name);
    if (im == NULL) return;
    w->xim->im = im;
    g_x.xcb_xim_set_im_callback(im, &calls, w);
    g_x.xcb_xim_set_use_compound_text(im, true);
    g_x.xcb_xim_set_use_utf8_string(im, true);
    g_x.xcb_xim_open(im, on_opened, true, w);
}

void native_xim_cursor(NativeWindow *w, const UiImeCursor *at) {
    if (w->xim == NULL) return;
    w->xim->at = *at;
    if (at->active != 0 && w->xim->im == NULL) open_xim(w);
    tell(w);
}

static void note_focus(NativeWindow *w, const xcb_focus_in_event_t *said) {
    if (said->detail == XCB_NOTIFY_DETAIL_POINTER || said->mode == XCB_NOTIFY_MODE_GRAB || said->mode == XCB_NOTIFY_MODE_UNGRAB) return;
    w->xim->has_keyboard = (said->response_type & 0x7F) == XCB_FOCUS_IN;
    tell(w);
}

bool native_xim_event(NativeWindow *w, void *event) {
    if (w->xim == NULL && (w->xim = calloc(1, sizeof *w->xim)) == NULL) return false;
    NativeXim *x = w->xim;
    uint8_t kind = ((xcb_generic_event_t *)event)->response_type;
    if (x->im != NULL && g_x.xcb_xim_filter_event(x->im, event)) return true;
    if ((kind & 0x7F) == XCB_FOCUS_IN || (kind & 0x7F) == XCB_FOCUS_OUT) note_focus(w, event);
    uint32_t mask = kind == XCB_KEY_PRESS ? XCB_EVENT_MASK_KEY_PRESS : kind == XCB_KEY_RELEASE ? XCB_EVENT_MASK_KEY_RELEASE : 0;
    if (!x->listens || (x->wants & mask) == 0) return false;
    /* `ui` hears of a release at once: it only counts the repeats of a key with it. */
    return g_x.xcb_xim_forward_event(x->im, x->ic, event) && kind == XCB_KEY_PRESS;
}

void native_xim_close(NativeWindow *w) {
    if (w->xim != NULL && w->xim->im != NULL) {
        g_x.xcb_xim_close(w->xim->im);
        g_x.xcb_xim_destroy(w->xim->im);
    }
    free(w->xim);
    w->xim = NULL;
}
#else
bool native_xim_event(NativeWindow *w, void *event) { (void)w; (void)event; return false; }
void native_xim_cursor(NativeWindow *w, const UiImeCursor *at) { (void)w; (void)at; }
void native_xim_close(NativeWindow *w) { (void)w; }
#endif
