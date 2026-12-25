/* The app's own connection to X11. Atoms are the same on every connection. */
#ifndef PHUX_NATIVE_X11_LINUX_H
#define PHUX_NATIVE_X11_LINUX_H

#include "ui_linux_tap.h"

#if __has_include(<xcb/xcb.h>) && __has_include(<xkbcommon/xkbcommon.h>)
#define NATIVE_HAS_X11
#include <xcb/xcb.h>

#define NATIVE_ATOMS(X) \
    X(CLIPBOARD, "CLIPBOARD") X(TARGETS, "TARGETS") X(INCR, "INCR") X(PID, "_NET_WM_PID") X(OURS, "PHUX_SELECTION") \
    X(PNG, "image/png") X(URIS, "text/uri-list") X(UTF8_MIME, "text/plain;charset=utf-8") X(UTF8, "UTF8_STRING") X(PLAIN, "text/plain") \
    X(DND_AWARE, "XdndAware") X(DND_TYPES, "XdndTypeList") X(DND_ENTER, "XdndEnter") X(DND_POSITION, "XdndPosition") \
    X(DND_STATUS, "XdndStatus") X(DND_LEAVE, "XdndLeave") X(DND_DROP, "XdndDrop") X(DND_FINISHED, "XdndFinished") \
    X(DND_COPY, "XdndActionCopy") X(DND_SELECTION, "XdndSelection")
#define NATIVE_ATOM(name, text) A_##name,
enum { NATIVE_ATOMS(NATIVE_ATOM) A_COUNT };

/* NULL where there is no X11. */
extern xcb_connection_t *native_x11;
extern xcb_atom_t native_atoms[A_COUNT];
bool native_x11_open(void);

/* What the owner of `selection` has as `target`, with a NUL after it, for the caller to free; or NULL. */
uint8_t *native_x11_fetch(xcb_atom_t selection, xcb_atom_t target, xcb_timestamp_t time, size_t *len);
#endif

#endif
