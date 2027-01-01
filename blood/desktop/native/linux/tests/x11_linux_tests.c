/* Native tests of drops, the clipboard's picture and what was selected last, on X11. Run in xvfb-run. This program has the
 * window, in the place of `ui`; a child of it is the other program. */
#define _GNU_SOURCE
#include "x11_linux.h"
#include "app_native.h"

#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/wait.h>
#include <unistd.h>

static int g_failed = 0;
#define CHECK(cond) do { if (!(cond)) { g_failed++; fprintf(stderr, "%s:%d: %s\n", __FILE__, __LINE__, #cond); } } while (0)

static UiLinuxTap g_tap;
static UiLinuxNative g_window = { .host = 7, .scale = 2 };
void blood_linux_tap(UiLinuxTap tap) { g_tap = tap; }
bool blood_linux_native(uint64_t host, UiLinuxNative *out) { *out = g_window; return host == g_window.host; }
void blood_linux_ime(uint64_t host, const char *preedit, int32_t caret, const char *commit) { (void)host; (void)preedit; (void)caret; (void)commit; }

/* ---- The other program ---- */

static xcb_atom_t atom(xcb_connection_t *x, const char *name) {
    xcb_intern_atom_reply_t *r = xcb_intern_atom_reply(x, xcb_intern_atom(x, 0, (uint16_t)strlen(name), name), NULL);
    xcb_atom_t a = r->atom;
    free(r);
    return a;
}

static void tell(xcb_connection_t *x, uint32_t me, const char *what, uint32_t a, uint32_t b, uint32_t c) {
    xcb_client_message_event_t said = { .response_type = XCB_CLIENT_MESSAGE, .format = 32, .window = g_window.window, .type = atom(x, what) };
    memcpy(said.data.data32, (uint32_t[]){ me, a, b, c, atom(x, "XdndActionCopy") }, 20);
    xcb_send_event(x, 0, g_window.window, 0, (const char *)&said);
}

/* A picture goes in two pieces and an empty one, each after the last was taken. */
static void in_pieces(xcb_connection_t *x, const xcb_selection_request_event_t *ask) {
    static const char *const pieces[] = { "one ", "two", "" };
    uint32_t events = XCB_EVENT_MASK_PROPERTY_CHANGE, size = 7;
    xcb_change_window_attributes(x, ask->requestor, XCB_CW_EVENT_MASK, &events);
    xcb_change_property(x, XCB_PROP_MODE_REPLACE, ask->requestor, ask->property, atom(x, "INCR"), 32, 1, &size);
    xcb_selection_notify_event_t said = { .response_type = XCB_SELECTION_NOTIFY, .requestor = ask->requestor, .selection = ask->selection, .target = ask->target, .property = ask->property };
    xcb_send_event(x, 0, ask->requestor, 0, (const char *)&said);
    xcb_flush(x);
    for (size_t i = 0; i < 3;) {
        xcb_property_notify_event_t *ev = (void *)xcb_wait_for_event(x);
        if ((ev->response_type & 0x7F) == XCB_PROPERTY_NOTIFY && ev->state == XCB_PROPERTY_DELETE) {
            xcb_change_property(x, XCB_PROP_MODE_REPLACE, ask->requestor, ask->property, ask->target, 8, (uint32_t)strlen(pieces[i]), pieces[i]);
            xcb_flush(x);
            i++;
        }
        free(ev);
    }
}

static void give(xcb_connection_t *x, const xcb_selection_request_event_t *ask) {
    const char *text = ask->selection == XCB_ATOM_PRIMARY ? "theirs" : "file:///tmp/a%20b\r\nhttps://example.com/\r\n";
    if (ask->target == atom(x, "image/png")) { in_pieces(x, ask); return; }
    xcb_change_property(x, XCB_PROP_MODE_REPLACE, ask->requestor, ask->property, ask->target, 8, (uint32_t)strlen(text), text);
    xcb_selection_notify_event_t said = { .response_type = XCB_SELECTION_NOTIFY, .requestor = ask->requestor, .selection = ask->selection, .target = ask->target, .property = ask->property };
    xcb_send_event(x, 0, ask->requestor, 0, (const char *)&said);
}

/* Has all three selections, drags to 20, 40 in the window, and drops once that is accepted. Then it only answers. */
static void other(int ready) {
    prctl(PR_SET_PDEATHSIG, SIGTERM);
    xcb_connection_t *x = xcb_connect(NULL, NULL);
    uint32_t me = xcb_generate_id(x), root = xcb_setup_roots_iterator(xcb_get_setup(x)).data->root;
    xcb_create_window(x, 0, me, root, 0, 0, 1, 1, 0, XCB_WINDOW_CLASS_INPUT_ONLY, XCB_COPY_FROM_PARENT, 0, NULL);
    const char *all[] = { "PRIMARY", "CLIPBOARD", "XdndSelection" };
    for (size_t i = 0; i < 3; i++) xcb_set_selection_owner(x, me, atom(x, all[i]), XCB_CURRENT_TIME);
    tell(x, me, "XdndEnter", 5u << 24, atom(x, "text/plain"), atom(x, "text/uri-list"));
    tell(x, me, "XdndPosition", 0, 20u << 16 | 40, 0);
    xcb_flush(x);
    (void)!write(ready, "", 1);
    for (xcb_generic_event_t *ev; (ev = xcb_wait_for_event(x)) != NULL; free(ev)) {
        const xcb_client_message_event_t *said = (void *)ev;
        if ((ev->response_type & 0x7F) == XCB_SELECTION_REQUEST) give(x, (void *)ev);
        else if (said->type == atom(x, "XdndStatus") && (said->data.data32[1] & 1)) tell(x, me, "XdndDrop", 0, XCB_CURRENT_TIME, 0);
        xcb_flush(x);
    }
    _exit(0);
}

/* ---- The app ---- */

/* Gives the window's events to the tap until there is one for the app. */
static size_t next_event(xcb_connection_t *x, uint8_t *out, size_t cap) {
    for (int i = 0; i < 200 && phux_native_app_event_len() == 0; i++) {
        for (xcb_generic_event_t *ev; (ev = xcb_poll_for_event(x)) != NULL; free(ev)) (void)g_tap(&g_window, UI_TAP_X11, ev);
        usleep(10000);
    }
    return phux_native_app_event_take(out, cap);
}

static void own_selection(void) {
    char out[16] = { 0 };
    phux_native_selected_write(7, (const uint8_t *)"ours", 4);
    CHECK(phux_native_selected_read(7, NULL, 0) == 4 && phux_native_selected_read(7, (uint8_t *)out, 16) == 4 && strcmp(out, "ours") == 0);
}

int main(void) {
    xcb_connection_t *x = xcb_connect(NULL, NULL);
    if (xcb_connection_has_error(x)) { fputs("x11_linux: no X server\n", stderr); return 1; }
    uint32_t root = xcb_setup_roots_iterator(xcb_get_setup(x)).data->root;
    g_window.display = x;
    g_window.window = xcb_generate_id(x);
    xcb_create_window(x, XCB_COPY_FROM_PARENT, g_window.window, root, 0, 0, 200, 200, 0, XCB_WINDOW_CLASS_INPUT_OUTPUT, XCB_COPY_FROM_PARENT, 0, NULL);
    xcb_flush(x);
    CHECK(phux_native_app_start() == NATIVE_OK && g_tap != NULL);
    CHECK(g_tap(&g_window, UI_TAP_OPENED, NULL));

    int ready[2];
    char byte, name[] = "/tmp/phux-native-XXXXXX", got[64] = { 0 };
    uint8_t event[256];
    (void)!pipe(ready);
    pid_t child = fork();
    if (child == 0) other(ready[1]);
    (void)!read(ready[0], &byte, 1);
    size_t len = next_event(x, event, sizeof event);
    static const char dropped[] = "p7\00010\00020\000/tmp/a b\000https://example.com/";
    CHECK(len == sizeof dropped && memcmp(event, dropped, len) == 0);

    CHECK(phux_native_selected_read(7, NULL, 0) == 6 && phux_native_selected_read(7, event, sizeof event) == 6 && memcmp(event, "theirs", 6) == 0);
    close(mkstemp(name));
    unlink(name);
    CHECK(phux_native_clipboard_save(7, (const uint8_t *)name, strlen(name)) == NATIVE_OK);
    FILE *png = fopen(name, "r");
    CHECK(png != NULL && fread(got, 1, sizeof got, png) == 7 && strcmp(got, "one two") == 0);
    unlink(name);
    own_selection();

    CHECK(phux_native_hold_key('p', 1 | 4, (const uint8_t *)"quick", 5) == NATIVE_OK && phux_native_hold_key(0, 0, NULL, 0) == NATIVE_OK);
    CHECK(phux_native_hold_key(0x4E00, 0, (const uint8_t *)"quick", 5) == NATIVE_ERR_FAILED);
    CHECK(g_tap(&g_window, UI_TAP_CLOSED, NULL) && phux_native_selected_read(7, NULL, 0) == 0);
    kill(child, SIGTERM);
    waitpid(child, NULL, 0);
    puts(g_failed == 0 ? "x11_linux: ok" : "x11_linux: FAILED");
    return g_failed != 0;
}
