/* Drops on X11: XDND, version 5 (https://www.freedesktop.org/wiki/Specifications/XDND). */
#define _GNU_SOURCE
#include "x11_linux.h"

#ifdef NATIVE_HAS_X11
#include <stdlib.h>

void native_xdnd_open(NativeWindow *w) {
    if (!native_x11_open()) return;
    uint32_t version = 5;
    xcb_change_property(native_x11, XCB_PROP_MODE_REPLACE, w->ui.window, native_atoms[A_DND_AWARE], XCB_ATOM_ATOM, 32, 1, &version);
    xcb_flush(native_x11);
}

static void tell(const NativeWindow *w, xcb_atom_t what, bool yes) {
    xcb_client_message_event_t said = { .response_type = XCB_CLIENT_MESSAGE, .format = 32, .window = w->drag_from, .type = what };
    said.data.data32[0] = w->ui.window;
    said.data.data32[1] = yes ? 1 : 0;
    said.data.data32[what == native_atoms[A_DND_STATUS] ? 4 : 2] = yes ? native_atoms[A_DND_COPY] : XCB_ATOM_NONE;
    xcb_send_event(native_x11, 0, w->drag_from, 0, (const char *)&said);
    xcb_flush(native_x11);
}

/* Files before text. */
static xcb_atom_t best_of(const xcb_atom_t *types, uint32_t n) {
    static const int wanted[] = { A_URIS, A_UTF8_MIME, A_UTF8, A_PLAIN };
    for (size_t i = 0; i < sizeof wanted / sizeof *wanted; i++) {
        for (uint32_t k = 0; k < n; k++) if (types[k] == native_atoms[wanted[i]]) return types[k];
    }
    return XCB_ATOM_NONE;
}

static void enter(NativeWindow *w, const uint32_t *data) {
    w->drag_from = data[0];
    /* Three types fit into the message; bit 0 says that there is a longer list. */
    if ((data[1] & 1) == 0) { w->drag_type = best_of(data + 2, 3); return; }
    xcb_get_property_reply_t *r = xcb_get_property_reply(
        native_x11, xcb_get_property(native_x11, 0, data[0], native_atoms[A_DND_TYPES], XCB_ATOM_ATOM, 0, 1024), NULL);
    w->drag_type = r != NULL ? best_of(xcb_get_property_value(r), (uint32_t)xcb_get_property_value_length(r) / 4) : XCB_ATOM_NONE;
    free(r);
}

static void move(NativeWindow *w, const uint32_t *data) {
    xcb_translate_coordinates_reply_t *r = xcb_translate_coordinates_reply(native_x11, xcb_translate_coordinates(
        native_x11, xcb_setup_roots_iterator(xcb_get_setup(native_x11)).data->root, w->ui.window, (int16_t)(data[2] >> 16), (int16_t)(data[2] & 0xFFFF)), NULL);
    if (r != NULL) {
        w->drag_x = r->dst_x / w->ui.scale;
        w->drag_y = r->dst_y / w->ui.scale;
    }
    free(r);
    tell(w, native_atoms[A_DND_STATUS], w->drag_type != XCB_ATOM_NONE);
}

static void drop(NativeWindow *w, xcb_timestamp_t time) {
    size_t len = 0;
    uint8_t *said = w->drag_type != XCB_ATOM_NONE ? native_x11_fetch(native_atoms[A_DND_SELECTION], w->drag_type, time, &len) : NULL;
    if (said != NULL) native_push_drop(w, w->drag_type == native_atoms[A_URIS] ? 'u' : 't', (char *)said);
    tell(w, native_atoms[A_DND_FINISHED], said != NULL);
    free(said);
}

bool native_xdnd_event(NativeWindow *w, const void *event) {
    const xcb_client_message_event_t *said = event;
    if ((said->response_type & 0x7F) != XCB_CLIENT_MESSAGE || said->format != 32 || native_x11 == NULL) return false;
    const uint32_t *data = said->data.data32;
    if (said->type == native_atoms[A_DND_ENTER]) { enter(w, data); return true; }
    if (w->drag_from == 0 || data[0] != w->drag_from) return false;
    if (said->type == native_atoms[A_DND_POSITION]) { move(w, data); return true; }
    if (said->type == native_atoms[A_DND_DROP]) drop(w, data[2]);
    else if (said->type != native_atoms[A_DND_LEAVE]) return false;
    w->drag_from = w->drag_type = 0;
    return true;
}
#else
void native_xdnd_open(NativeWindow *w) { (void)w; }
bool native_xdnd_event(NativeWindow *w, const void *event) { (void)w; (void)event; return false; }
#endif
