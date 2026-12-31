/* The windows that `ui` has open, and who hears what the display says to them. */
#define _GNU_SOURCE
#include "clip_save.h"
#include "events_linux.h"
#include "ui_linux_tap.h"

#include <stdio.h>
#include <time.h>

NativeWindow *native_windows;

NativeWindow *native_window(uint64_t host) {
    NativeWindow *w = native_windows;
    while (w != NULL && w->ui.host != host) w = w->next;
    if (w != NULL) (void)blood_linux_native(host, &w->ui);
    return w;
}

static void opened(const UiLinuxNative *ui) {
    NativeWindow *w = calloc(1, sizeof *w);
    if (w == NULL) return;
    *w = (NativeWindow){ .next = native_windows, .ui = *ui };
    native_windows = w;
    if (ui->window != 0) native_xdnd_open(w);
    else native_wayland_open(w);
}

static void closed(NativeWindow *w) {
    NativeWindow **at = &native_windows;
    while (*at != w) at = &(*at)->next;
    *at = w->next;
    native_xim_close(w);
    native_wayland_close(w);
    native_reader_close(w);
    free(w);
}

static bool tap(const UiLinuxNative *ui, uint32_t what, void *said) {
    if (what == UI_TAP_OPENED) { opened(ui); return true; }
    NativeWindow *w = native_windows;
    while (w != NULL && w->ui.host != ui->host) w = w->next;
    if (w == NULL) return false;
    w->ui = *ui;
    switch (what) {
        case UI_TAP_X11: return native_xim_event(w, said) || native_xdnd_event(w, said);
        case UI_TAP_OFFER: return native_wayland_offer(w, said);
        case UI_TAP_CURSOR: native_xim_cursor(w, said); native_reader_cursor(w, said); return true;
        case UI_TAP_CLOSED: closed(w); return true;
        default: return false;
    }
}

void native_tap_windows(void) { if (blood_linux_tap) blood_linux_tap(tap); }

int32_t phux_native_see_through(uint64_t window, uint32_t on) {
    return blood_linux_see_through && blood_linux_see_through(window, on != 0) ? NATIVE_OK : NATIVE_ERR_UNSUPPORTED;
}

/* ---- Drops ---- */

#define MOST_DROPPED 256

void native_push_drop(const NativeWindow *w, char kind, const char *said) {
    char host[24], x[16], y[16];
    snprintf(host, sizeof host, "%llu", (unsigned long long)w->ui.host);
    snprintf(x, sizeof x, "%d", (int)w->drag_x);
    snprintf(y, sizeof y, "%d", (int)w->drag_y);
    const char *texts[4 + MOST_DROPPED] = { host, x, y, said };
    if (kind == 't') { native_push_event('t', texts, 4); return; }
    char *list = strdup(said), *paths[MOST_DROPPED], *rest = list;
    size_t n = 0, owned = 0;
    for (char *url; n < MOST_DROPPED && (url = strsep(&rest, "\r\n")) != NULL;) {
        if (url[0] == 0 || url[0] == '#') continue;
        char *path = native_path_of(url);
        if (path != NULL) paths[owned++] = path;
        texts[3 + n++] = path != NULL ? path : url;
    }
    if (n > 0) native_push_event('p', texts, 3 + n);
    while (owned > 0) free(paths[--owned]);
    free(list);
}

/* ---- The clipboard's picture, and what was selected last ---- */

NativeOwn native_own;

void native_own_forget(void) {
    free(native_own.text);
    native_own = (NativeOwn){ 0 };
}

bool native_own_keep(const uint8_t *text, size_t len) {
    native_own_forget();
    native_own.text = malloc(len);
    if (native_own.text != NULL) memcpy(native_own.text, text, native_own.len = len);
    return native_own.text != NULL;
}

uint8_t *native_own_copy(size_t *len) {
    uint8_t *copy = native_own.text != NULL ? malloc(native_own.len) : NULL;
    if (copy != NULL) memcpy(copy, native_own.text, *len = native_own.len);
    return copy;
}

int64_t native_now_ms(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (int64_t)t.tv_sec * 1000 + t.tv_nsec / 1000000;
}

int32_t phux_native_clipboard_save(uint64_t window, const uint8_t *path, uint64_t path_len) {
    NativeWindow *w = native_window(window);
    size_t len = 0;
    uint8_t *png = w == NULL ? NULL : w->ui.window != 0 ? native_x11_png(&len) : native_wayland_png(w, &len);
    int32_t rc = png != NULL ? clip_save(path, path_len, png, len) : NATIVE_ERR_FAILED;
    free(png);
    return rc;
}

uint64_t phux_native_selected_read(uint64_t window, uint8_t *out, uint64_t cap) {
    static uint8_t *got;
    static size_t len;
    if (cap == 0) {
        NativeWindow *w = native_window(window);
        free(got);
        len = 0;
        got = w == NULL ? NULL : w->ui.window != 0 ? native_x11_selected(&len) : native_wayland_selected(w, &len);
    } else if (got != NULL && cap >= len) memcpy(out, got, len);
    return len;
}

void phux_native_selected_write(uint64_t window, const uint8_t *text, uint64_t len) {
    NativeWindow *w = native_window(window);
    if (w == NULL || len == 0 || len > NATIVE_TEXT_MOST) return;
    if (w->ui.window != 0) native_x11_select(text, len);
    else native_wayland_select(w, text, len);
}
