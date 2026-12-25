/* Drops, the picture on the clipboard, and what was selected last, on Wayland. `ui` dispatches its connection, so
 * what is bound here is heard with it. */
#define _GNU_SOURCE
#include "ui_linux_tap.h"

#if __has_include(<wayland-client.h>) && __has_include("third_party/primary-selection-unstable-v1-client-protocol.h")
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <wayland-client.h>
#include "third_party/primary-selection-unstable-v1-client-protocol.h"
#include "third_party/primary-selection-unstable-v1-protocol.c"

NATIVE_LIBRARY("wayland-client");

#define UTF8 "text/plain;charset=utf-8"
#define URIS "text/uri-list"
#define PNG  "image/png"
#define OFFERS 8

/* An offer names its types before it is said what it is for. */
typedef struct Offer { void *id; bool uris, png, utf8, text; } Offer;

typedef struct NativeWayland {
    struct wl_registry *registry;
    struct zwp_primary_selection_device_manager_v1 *manager;
    struct zwp_primary_selection_device_v1 *device;
    Offer offers[OFFERS]; /* the newest last */
    Offer clipboard, selected, drag;
} NativeWayland;

/* What a window of ours selected last, while nobody has selected since. */
static struct { uint8_t *text; size_t len; struct zwp_primary_selection_source_v1 *source; void *display; } g_own;

/* ---- Offers ---- */

static void note_type(NativeWayland *l, void *id, const char *type) {
    Offer *o = &l->offers[OFFERS - 1];
    while (o > l->offers && o->id != id) o--;
    if (o->id != id) {
        memmove(l->offers, l->offers + 1, sizeof l->offers - sizeof *o);
        o = &l->offers[OFFERS - 1];
        *o = (Offer){ .id = id };
    }
    o->uris |= strcmp(type, URIS) == 0;
    o->png |= strcmp(type, PNG) == 0;
    o->utf8 |= strcmp(type, UTF8) == 0;
    o->text |= strcmp(type, "text/plain") == 0 || strcmp(type, "UTF8_STRING") == 0;
}

static Offer take_offer(NativeWayland *l, void *id) {
    for (size_t i = 0; id != NULL && i < OFFERS; i++) {
        Offer found = l->offers[i];
        if (found.id != id) continue;
        l->offers[i] = (Offer){ 0 };
        return found;
    }
    return (Offer){ 0 };
}

static const char *text_type(const Offer *o) { return o->utf8 ? UTF8 : o->text ? "text/plain" : NULL; }
static const char *drag_type(const Offer *o) { return o->uris ? URIS : text_type(o); }

/* ---- Reading ---- */

static int64_t now_ms(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (int64_t)t.tv_sec * 1000 + t.tv_nsec / 1000000;
}

/* All that comes from `fd`, and a NUL after it; NULL when that is nothing, too much, or takes too long. */
static uint8_t *read_all(int fd, size_t most, int idle_ms, size_t *len) {
    size_t cap = 65536, got = 0;
    uint8_t *bytes = malloc(cap + 1);
    int64_t end = now_ms() + NATIVE_MOST_MS;
    bool whole = false;
    struct pollfd ready = { .fd = fd, .events = POLLIN };
    while (bytes != NULL && now_ms() < end && poll(&ready, 1, idle_ms) > 0) {
        if (got == cap) {
            uint8_t *more = cap < most ? realloc(bytes, cap * 2 + 1) : NULL;
            if (more == NULL) break;
            bytes = more;
            cap *= 2;
        }
        ssize_t n = read(fd, bytes + got, cap - got);
        if (n == 0) { whole = got > 0; break; }
        if (n < 0 && errno != EINTR) break;
        if (n > 0) got += (size_t)n;
    }
    if (!whole) { free(bytes); return NULL; }
    bytes[got] = 0;
    *len = got;
    return bytes;
}

/* `receive` is the request of an offer of either protocol: both have the type and the descriptor. */
static uint8_t *receive(const NativeWindow *w, void *offer, uint32_t request, const char *type, size_t *len) {
    int fds[2];
    if (pipe2(fds, O_CLOEXEC) != 0) return NULL;
    wl_proxy_marshal_flags(offer, request, NULL, wl_proxy_get_version(offer), 0, type, fds[1]);
    close(fds[1]);
    wl_display_flush(w->ui.display);
    bool png = strcmp(type, PNG) == 0;
    uint8_t *bytes = read_all(fds[0], png ? NATIVE_PNG_MOST : NATIVE_TEXT_MOST, png ? NATIVE_PNG_IDLE_MS : NATIVE_TEXT_IDLE_MS, len);
    close(fds[0]);
    return bytes;
}

uint8_t *native_wayland_png(NativeWindow *w, size_t *len) {
    const Offer *o = w->wayland != NULL ? &w->wayland->clipboard : NULL;
    return o != NULL && o->png ? receive(w, o->id, WL_DATA_OFFER_RECEIVE, PNG, len) : NULL;
}

/* ---- Drops ---- */

static bool enter(NativeWindow *w, const UiLinuxOffer *said) {
    Offer *o = &w->wayland->drag;
    *o = take_offer(w->wayland, said->offer);
    if (drag_type(o) == NULL) return false;
    wl_data_offer_accept(said->offer, said->serial, drag_type(o));
    return true;
}

static void dropped(NativeWindow *w) {
    const Offer *o = &w->wayland->drag;
    if (drag_type(o) == NULL) return;
    size_t len = 0;
    uint8_t *said = receive(w, o->id, WL_DATA_OFFER_RECEIVE, drag_type(o), &len);
    if (said != NULL) native_push_drop(w, o->uris ? 'u' : 't', (char *)said);
    free(said);
}

bool native_wayland_offer(NativeWindow *w, const UiLinuxOffer *said) {
    NativeWayland *l = w->wayland;
    if (l == NULL) return false;
    if (said->phase == UI_OFFER_ENTER || said->phase == UI_OFFER_MOTION) {
        w->drag_x = said->x;
        w->drag_y = said->y;
    }
    switch (said->phase) {
        case UI_OFFER_TYPE: note_type(l, said->offer, said->type); return false;
        case UI_OFFER_SELECTION: l->clipboard = take_offer(l, said->offer); return false;
        case UI_OFFER_ENTER: return enter(w, said);
        case UI_OFFER_MOTION: return true;
        case UI_OFFER_DROP: dropped(w); return true;
        case UI_OFFER_LEAVE: l->drag = (Offer){ 0 }; return true;
    }
    return false;
}

/* ---- What was selected last ---- */

static void on_type(void *l, struct zwp_primary_selection_offer_v1 *id, const char *type) { note_type(l, id, type); }
static const struct zwp_primary_selection_offer_v1_listener g_on_offer = { .offer = on_type };

static void on_offer(void *l, struct zwp_primary_selection_device_v1 *device, struct zwp_primary_selection_offer_v1 *id) {
    (void)device;
    zwp_primary_selection_offer_v1_add_listener(id, &g_on_offer, l);
}

static void forget_selected(NativeWayland *l) {
    if (l->selected.id != NULL) zwp_primary_selection_offer_v1_destroy(l->selected.id);
    l->selected = (Offer){ 0 };
}

static void on_selected(void *data, struct zwp_primary_selection_device_v1 *device, struct zwp_primary_selection_offer_v1 *id) {
    (void)device;
    NativeWayland *l = data;
    forget_selected(l);
    l->selected = take_offer(l, id);
    l->selected.id = id;
}
static const struct zwp_primary_selection_device_v1_listener g_on_device = { .data_offer = on_offer, .selection = on_selected };

static void on_global(void *data, struct wl_registry *registry, uint32_t name, const char *interface, uint32_t version) {
    (void)version;
    NativeWindow *w = data;
    NativeWayland *l = w->wayland;
    if (w->ui.seat == NULL || strcmp(interface, zwp_primary_selection_device_manager_v1_interface.name) != 0) return;
    l->manager = wl_registry_bind(registry, name, &zwp_primary_selection_device_manager_v1_interface, 1);
    l->device = zwp_primary_selection_device_manager_v1_get_device(l->manager, w->ui.seat);
    zwp_primary_selection_device_v1_add_listener(l->device, &g_on_device, l);
}
static void on_global_gone(void *data, struct wl_registry *registry, uint32_t name) { (void)data; (void)registry; (void)name; }
static const struct wl_registry_listener g_on_registry = { .global = on_global, .global_remove = on_global_gone };

void native_wayland_open(NativeWindow *w) {
    w->wayland = calloc(1, sizeof *w->wayland);
    if (w->wayland == NULL) return;
    w->wayland->registry = wl_display_get_registry(w->ui.display);
    wl_registry_add_listener(w->wayland->registry, &g_on_registry, w);
}

static void forget_own(void) {
    if (g_own.source != NULL) zwp_primary_selection_source_v1_destroy(g_own.source);
    free(g_own.text);
    memset(&g_own, 0, sizeof g_own);
}

void native_wayland_close(NativeWindow *w) {
    NativeWayland *l = w->wayland;
    if (l == NULL) return;
    /* The source belongs to the connection that ends. */
    if (g_own.source != NULL && g_own.display == w->ui.display) forget_own();
    forget_selected(l);
    if (l->device != NULL) zwp_primary_selection_device_v1_destroy(l->device);
    if (l->manager != NULL) zwp_primary_selection_device_manager_v1_destroy(l->manager);
    wl_registry_destroy(l->registry);
    free(l);
}

uint8_t *native_wayland_selected(NativeWindow *w, size_t *len) {
    const Offer *o = w->wayland != NULL ? &w->wayland->selected : NULL;
    if (g_own.text == NULL) return o != NULL && text_type(o) != NULL ? receive(w, o->id, ZWP_PRIMARY_SELECTION_OFFER_V1_RECEIVE, text_type(o), len) : NULL;
    uint8_t *copy = malloc(g_own.len);
    if (copy != NULL) memcpy(copy, g_own.text, *len = g_own.len);
    return copy;
}

/* Who asked may be slow to read, and the app does not wait long for that. */
static void on_send(void *data, struct zwp_primary_selection_source_v1 *source, const char *type, int32_t fd) {
    (void)data; (void)source; (void)type;
    (void)fcntl(fd, F_SETFL, O_NONBLOCK);
    struct pollfd ready = { .fd = fd, .events = POLLOUT };
    /* Who asked may be gone. */
    sigset_t pipe, before;
    sigemptyset(&pipe);
    sigaddset(&pipe, SIGPIPE);
    pthread_sigmask(SIG_BLOCK, &pipe, &before);
    for (size_t at = 0; at < g_own.len && poll(&ready, 1, NATIVE_TEXT_IDLE_MS) > 0;) {
        ssize_t n = write(fd, g_own.text + at, g_own.len - at);
        if (n < 0 && errno != EINTR && errno != EAGAIN) break;
        if (n > 0) at += (size_t)n;
    }
    close(fd);
    (void)sigtimedwait(&pipe, NULL, &(struct timespec){ 0 });
    pthread_sigmask(SIG_SETMASK, &before, NULL);
}
static void on_cancelled(void *data, struct zwp_primary_selection_source_v1 *source) {
    (void)data;
    if (g_own.source == source) forget_own();
}
static const struct zwp_primary_selection_source_v1_listener g_on_source = { .send = on_send, .cancelled = on_cancelled };

void native_wayland_select(NativeWindow *w, const uint8_t *text, size_t len) {
    NativeWayland *l = w->wayland;
    forget_own();
    if (l == NULL || (g_own.text = malloc(len)) == NULL) return;
    memcpy(g_own.text, text, g_own.len = len);
    /* Without the protocol it still goes from one window of ours to another. */
    if (l->device == NULL) return;
    g_own.display = w->ui.display;
    g_own.source = zwp_primary_selection_device_manager_v1_create_source(l->manager);
    zwp_primary_selection_source_v1_add_listener(g_own.source, &g_on_source, NULL);
    zwp_primary_selection_source_v1_offer(g_own.source, UTF8);
    zwp_primary_selection_source_v1_offer(g_own.source, "text/plain");
    zwp_primary_selection_source_v1_offer(g_own.source, "UTF8_STRING");
    zwp_primary_selection_device_v1_set_selection(l->device, g_own.source, w->ui.serial);
    wl_display_flush(w->ui.display);
}
#else
void native_wayland_open(NativeWindow *w) { (void)w; }
void native_wayland_close(NativeWindow *w) { (void)w; }
bool native_wayland_offer(NativeWindow *w, const UiLinuxOffer *offer) { (void)w; (void)offer; return false; }
uint8_t *native_wayland_png(NativeWindow *w, size_t *len) { (void)w; (void)len; return NULL; }
uint8_t *native_wayland_selected(NativeWindow *w, size_t *len) { (void)w; (void)len; return NULL; }
void native_wayland_select(NativeWindow *w, const uint8_t *text, size_t len) { (void)w; (void)text; (void)len; }
#endif
