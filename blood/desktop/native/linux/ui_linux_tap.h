/* What `ui` tells of its windows (patch 0001), and what the files here keep of each. The first half is as in
 * `ui`'s own linux/ui_linux.h. */
#ifndef PHUX_NATIVE_UI_LINUX_TAP_H
#define PHUX_NATIVE_UI_LINUX_TAP_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "app_native.h"

enum { UI_TAP_X11 = 1, UI_TAP_OFFER, UI_TAP_CURSOR, UI_TAP_OPENED, UI_TAP_CLOSED };
typedef struct UiLinuxNative {
    uint64_t host;
    void    *display;
    void    *seat;
    uint32_t serial;
    uint32_t window;
    float    scale;
} UiLinuxNative;
typedef struct UiLinuxOffer {
    enum { UI_OFFER_TYPE, UI_OFFER_SELECTION, UI_OFFER_ENTER, UI_OFFER_MOTION, UI_OFFER_DROP, UI_OFFER_LEAVE } phase;
    void       *offer;
    const char *type;
    uint32_t    serial;
    double      x, y;
} UiLinuxOffer;
typedef struct UiImeCursor { float x, y, w, h; uint32_t sel_start, sel_end, active, pad; } UiImeCursor;
typedef bool (*UiLinuxTap)(const UiLinuxNative *window, uint32_t what, void *said);

/* A test of this package alone is without `ui`. */
extern void blood_linux_tap(UiLinuxTap tap) __attribute__((weak));
extern bool blood_linux_native(uint64_t host, UiLinuxNative *out) __attribute__((weak));
extern bool blood_linux_see_through(uint64_t host, bool on) __attribute__((weak));
extern void blood_linux_ime(uint64_t host, const char *preedit, int32_t caret, const char *commit) __attribute__((weak));
extern uint64_t blood_ui_post_event(uint64_t host, uint64_t kind, uint64_t mods, int64_t a, int64_t b) __attribute__((weak));

/* An open window. Each has a connection of its own to the display. */
typedef struct NativeWindow {
    struct NativeWindow *next;
    UiLinuxNative ui;
    uint32_t drag_from, drag_type; /* X11: the window that is dragged from, and what is asked of it; 0 for none */
    double drag_x, drag_y;
    struct NativeXim *xim;
    struct NativeWayland *wayland;
    NativeNode *nodes; /* what a screen reader was told last, and its texts */
    char *said;
    uint64_t count, said_len;
    uint32_t selected[2]; /* of the field with the keyboard, in UTF-16; the caret is last */
    bool caret_moved;
} NativeWindow;

void native_tap_windows(void);
extern NativeWindow *native_windows;
NativeWindow *native_window(uint64_t host);

/* Screen readers (reader_linux.c). */
void native_reader_cursor(NativeWindow *w, const UiImeCursor *at);
void native_reader_close(NativeWindow *w);

/* 'u' has a text/uri-list, 't' text. Both end in NUL. */
void native_push_drop(const NativeWindow *w, char kind, const char *said);

/* X11 (x11_linux.c, drop_linux.c, xim_linux.c). The bool says that the event is not for `ui`. */
void native_xdnd_open(NativeWindow *w);
bool native_xdnd_event(NativeWindow *w, const void *event);
bool native_xim_event(NativeWindow *w, void *event);
void native_xim_cursor(NativeWindow *w, const UiImeCursor *at);
void native_xim_close(NativeWindow *w);
/* Adds where the window is on the screen, which Wayland does not say. */
void native_x11_origin(const NativeWindow *w, int32_t *x, int32_t *y);
uint8_t *native_x11_png(size_t *len);
uint8_t *native_x11_selected(size_t *len);
void native_x11_select(const uint8_t *text, size_t len);

/* Wayland (wayland_linux.c). */
void native_wayland_open(NativeWindow *w);
void native_wayland_close(NativeWindow *w);
bool native_wayland_offer(NativeWindow *w, const UiLinuxOffer *offer);
uint8_t *native_wayland_png(NativeWindow *w, size_t *len);
uint8_t *native_wayland_selected(NativeWindow *w, size_t *len);
void native_wayland_select(NativeWindow *w, const uint8_t *text, size_t len);

/* What a window of ours selected last, while nobody has selected since. */
typedef struct NativeOwn { uint8_t *text; size_t len; } NativeOwn;
extern NativeOwn native_own;
bool native_own_keep(const uint8_t *text, size_t len);
void native_own_forget(void);
uint8_t *native_own_copy(size_t *len);

int64_t native_now_ms(void);

/* For another program that is slow, or gives too much. */
#define NATIVE_TEXT_MOST ((size_t)4u << 20)
#define NATIVE_PNG_MOST  ((size_t)64u << 20)
#define NATIVE_TEXT_IDLE_MS 100
#define NATIVE_PNG_IDLE_MS  1000 /* It may only encode the picture now. */
#define NATIVE_MOST_MS      3000

/* The libraries that `ui` links too, named only where their headers are. */
#define NATIVE_LIBRARY(name) __asm__(".section .deplibs,\"MS\",%0x6fff4c04,1\n.asciz \"" name "\"\n.previous")

#endif
