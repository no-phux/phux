/* Whether the desktop is dark, and whether it wants less motion (org.freedesktop.portal.Settings). See ../app_native.h. */
#include "bus_linux.h"

#ifdef NATIVE_HAS_BUS
#include <stdio.h>
#include <string.h>

#define SETTINGS "org.freedesktop.portal.Settings"
#define LOOKS    "org.freedesktop.appearance"
#define SCHEME   "color-scheme"
#define STILL    "reduced-motion"
/* What older portals say of GNOME, which do not know STILL. */
#define GNOME    "org.gnome.desktop.interface"
#define MOVES    "enable-animations"

/* The number or the yes or no of that setting. `it` is at the value, in one variant or, from Read, in two. In
 * a color scheme 1 is dark, 2 light, and anything else no wish. */
static void tell(DBusMessageIter *it, const char *key) {
    DBusMessageIter inner;
    while (dbus_message_iter_get_arg_type(it) == DBUS_TYPE_VARIANT) {
        dbus_message_iter_recurse(it, &inner);
        *it = inner;
    }
    int type = dbus_message_iter_get_arg_type(it);
    if (type != (strcmp(key, MOVES) == 0 ? DBUS_TYPE_BOOLEAN : DBUS_TYPE_UINT32)) return;
    dbus_uint32_t value = 0;
    dbus_message_iter_get_basic(it, &value);
    const char *says = strcmp(key, SCHEME) == 0 ? (value == 2 ? "light" : "dark")
        : (strcmp(key, STILL) == 0) == (value == 1) ? "still" : "moving";
    native_push_event('d', &says, 1);
}

static bool answered(DBusPendingCall *pending, const char *key) {
    DBusMessage *msg = native_answer_to(pending, NULL);
    if (msg == NULL) return false;
    DBusMessageIter it;
    if (dbus_message_iter_init(msg, &it)) tell(&it, key);
    dbus_message_unref(msg);
    return true;
}

static int32_t ask(const char *space, const char *key, DBusPendingCallNotifyFunction then) {
    DBusMessage *msg = dbus_message_new_method_call(PORTAL, PORTAL_PATH, SETTINGS, "Read");
    if (msg == NULL) return NATIVE_ERR_FAILED;
    dbus_message_append_args(msg, DBUS_TYPE_STRING, &space, DBUS_TYPE_STRING, &key, DBUS_TYPE_INVALID);
    return native_call(msg, then, NULL);
}

static void hear(const char *space) {
    char rule[256];
    snprintf(rule, sizeof rule, "type='signal',sender='" PORTAL "',interface='" SETTINGS "',member='SettingChanged',arg0='%s'", space);
    dbus_bus_add_match(native_bus, rule, NULL);
}

/* A desktop without this portal says nothing: the app stays dark, and moves. */
static void scheme_answered(DBusPendingCall *pending, void *data) { (void)data; answered(pending, SCHEME); }
static void moves_answered(DBusPendingCall *pending, void *data) { (void)data; answered(pending, MOVES); }
static void still_answered(DBusPendingCall *pending, void *data) {
    (void)data;
    if (answered(pending, STILL)) return;
    hear(GNOME);
    ask(GNOME, MOVES, moves_answered);
}

void native_look_changed(DBusMessage *msg) {
    const char *space = NULL, *key = NULL;
    if (!dbus_message_get_args(msg, NULL, DBUS_TYPE_STRING, &space, DBUS_TYPE_STRING, &key, DBUS_TYPE_INVALID)) return;
    bool ours = strcmp(space, LOOKS) == 0 && (strcmp(key, SCHEME) == 0 || strcmp(key, STILL) == 0);
    if (!ours && !(strcmp(space, GNOME) == 0 && strcmp(key, MOVES) == 0)) return;
    DBusMessageIter it;
    dbus_message_iter_init(msg, &it);
    dbus_message_iter_next(&it);
    dbus_message_iter_next(&it);
    tell(&it, key);
}

int32_t phux_native_watch_look(void) {
    if (native_bus == NULL) return NATIVE_ERR_UNSUPPORTED;
    hear(LOOKS);
    int32_t asked = ask(LOOKS, SCHEME, scheme_answered);
    return asked == NATIVE_OK ? ask(LOOKS, STILL, still_answered) : asked;
}
#else
int32_t phux_native_watch_look(void) { return NATIVE_ERR_UNSUPPORTED; }
#endif
