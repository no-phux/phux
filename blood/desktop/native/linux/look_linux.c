/* Whether the desktop is dark (org.freedesktop.portal.Settings). See ../app_native.h. */
#include "bus_linux.h"

#ifdef NATIVE_HAS_BUS
#include <string.h>

#define SETTINGS "org.freedesktop.portal.Settings"
#define LOOKS    "org.freedesktop.appearance"
#define SCHEME   "color-scheme"

/* `it` is at the value, in one variant or, from Read, in two. 1 is dark, 2 light, and anything else no wish. */
static void tell_look(DBusMessageIter *it) {
    DBusMessageIter inner;
    while (dbus_message_iter_get_arg_type(it) == DBUS_TYPE_VARIANT) {
        dbus_message_iter_recurse(it, &inner);
        *it = inner;
    }
    if (dbus_message_iter_get_arg_type(it) != DBUS_TYPE_UINT32) return;
    dbus_uint32_t scheme = 0;
    dbus_message_iter_get_basic(it, &scheme);
    const char *look = scheme == 2 ? "light" : "dark";
    native_push_event('d', &look, 1);
}

/* A desktop without this portal says nothing, and the app stays dark. */
static void look_answered(DBusPendingCall *pending, void *data) {
    (void)data;
    DBusMessage *msg = native_answer_to(pending, NULL);
    if (msg == NULL) return;
    DBusMessageIter it;
    if (dbus_message_iter_init(msg, &it)) tell_look(&it);
    dbus_message_unref(msg);
}

void native_look_changed(DBusMessage *msg) {
    const char *space = NULL, *key = NULL;
    if (!dbus_message_get_args(msg, NULL, DBUS_TYPE_STRING, &space, DBUS_TYPE_STRING, &key, DBUS_TYPE_INVALID)) return;
    if (strcmp(space, LOOKS) != 0 || strcmp(key, SCHEME) != 0) return;
    DBusMessageIter it;
    dbus_message_iter_init(msg, &it);
    dbus_message_iter_next(&it);
    dbus_message_iter_next(&it);
    tell_look(&it);
}

int32_t phux_native_watch_look(void) {
    if (native_bus == NULL) return NATIVE_ERR_UNSUPPORTED;
    dbus_bus_add_match(native_bus, "type='signal',sender='" PORTAL "',interface='" SETTINGS "',member='SettingChanged',arg0='" LOOKS "'", NULL);
    DBusMessage *msg = dbus_message_new_method_call(PORTAL, PORTAL_PATH, SETTINGS, "Read");
    if (msg == NULL) return NATIVE_ERR_FAILED;
    const char *space = LOOKS, *key = SCHEME;
    dbus_message_append_args(msg, DBUS_TYPE_STRING, &space, DBUS_TYPE_STRING, &key, DBUS_TYPE_INVALID);
    return native_call(msg, look_answered, NULL);
}
#else
int32_t phux_native_watch_look(void) { return NATIVE_ERR_UNSUPPORTED; }
#endif
