/* The functions of libdbus the files here use; see bus_linux.c. A new one goes into both lists. */
#ifndef PHUX_NATIVE_BUS_CALLS_H
#define PHUX_NATIVE_BUS_CALLS_H

#define NATIVE_BUS_CALLS(X) \
    X(dbus_bus_add_match) \
    X(dbus_bus_get_private) \
    X(dbus_bus_get_unique_name) \
    X(dbus_bus_register) \
    X(dbus_connection_add_filter) \
    X(dbus_connection_close) \
    X(dbus_connection_dispatch) \
    X(dbus_connection_flush) \
    X(dbus_connection_get_is_connected) \
    X(dbus_connection_get_unix_fd) \
    X(dbus_connection_open_private) \
    X(dbus_connection_read_write) \
    X(dbus_connection_send) \
    X(dbus_connection_send_with_reply) \
    X(dbus_connection_set_exit_on_disconnect) \
    X(dbus_connection_unref) \
    X(dbus_free_string_array) \
    X(dbus_message_append_args) \
    X(dbus_message_get_args) \
    X(dbus_message_get_error_name) \
    X(dbus_message_get_member) \
    X(dbus_message_get_path) \
    X(dbus_message_get_sender) \
    X(dbus_message_get_type) \
    X(dbus_message_has_sender) \
    X(dbus_message_is_method_call) \
    X(dbus_message_is_signal) \
    X(dbus_message_iter_append_basic) \
    X(dbus_message_iter_append_fixed_array) \
    X(dbus_message_iter_close_container) \
    X(dbus_message_iter_get_arg_type) \
    X(dbus_message_iter_get_basic) \
    X(dbus_message_iter_get_element_type) \
    X(dbus_message_iter_init) \
    X(dbus_message_iter_init_append) \
    X(dbus_message_iter_next) \
    X(dbus_message_iter_open_container) \
    X(dbus_message_iter_recurse) \
    X(dbus_message_new_error) \
    X(dbus_message_new_method_call) \
    X(dbus_message_new_method_return) \
    X(dbus_message_new_signal) \
    X(dbus_message_set_auto_start) \
    X(dbus_message_set_no_reply) \
    X(dbus_message_unref) \
    X(dbus_pending_call_set_notify) \
    X(dbus_pending_call_steal_reply) \
    X(dbus_pending_call_unref) \
    X(dbus_validate_utf8)

typedef struct NativeBusCalls {
#define DECLARE(name) typeof(name) *name;
    NATIVE_BUS_CALLS(DECLARE)
#undef DECLARE
} NativeBusCalls;
extern NativeBusCalls native_bus_calls;

/* Whether they are there. Call none before. */
bool native_bus_load(void);

#ifndef NATIVE_BUS_BY_LINK
#define dbus_bus_add_match native_bus_calls.dbus_bus_add_match
#define dbus_bus_get_private native_bus_calls.dbus_bus_get_private
#define dbus_bus_get_unique_name native_bus_calls.dbus_bus_get_unique_name
#define dbus_bus_register native_bus_calls.dbus_bus_register
#define dbus_connection_add_filter native_bus_calls.dbus_connection_add_filter
#define dbus_connection_close native_bus_calls.dbus_connection_close
#define dbus_connection_dispatch native_bus_calls.dbus_connection_dispatch
#define dbus_connection_flush native_bus_calls.dbus_connection_flush
#define dbus_connection_get_is_connected native_bus_calls.dbus_connection_get_is_connected
#define dbus_connection_get_unix_fd native_bus_calls.dbus_connection_get_unix_fd
#define dbus_connection_open_private native_bus_calls.dbus_connection_open_private
#define dbus_connection_read_write native_bus_calls.dbus_connection_read_write
#define dbus_connection_send native_bus_calls.dbus_connection_send
#define dbus_connection_send_with_reply native_bus_calls.dbus_connection_send_with_reply
#define dbus_connection_set_exit_on_disconnect native_bus_calls.dbus_connection_set_exit_on_disconnect
#define dbus_connection_unref native_bus_calls.dbus_connection_unref
#define dbus_free_string_array native_bus_calls.dbus_free_string_array
#define dbus_message_append_args native_bus_calls.dbus_message_append_args
#define dbus_message_get_args native_bus_calls.dbus_message_get_args
#define dbus_message_get_error_name native_bus_calls.dbus_message_get_error_name
#define dbus_message_get_member native_bus_calls.dbus_message_get_member
#define dbus_message_get_path native_bus_calls.dbus_message_get_path
#define dbus_message_get_sender native_bus_calls.dbus_message_get_sender
#define dbus_message_get_type native_bus_calls.dbus_message_get_type
#define dbus_message_has_sender native_bus_calls.dbus_message_has_sender
#define dbus_message_is_method_call native_bus_calls.dbus_message_is_method_call
#define dbus_message_is_signal native_bus_calls.dbus_message_is_signal
#define dbus_message_iter_append_basic native_bus_calls.dbus_message_iter_append_basic
#define dbus_message_iter_append_fixed_array native_bus_calls.dbus_message_iter_append_fixed_array
#define dbus_message_iter_close_container native_bus_calls.dbus_message_iter_close_container
#define dbus_message_iter_get_arg_type native_bus_calls.dbus_message_iter_get_arg_type
#define dbus_message_iter_get_basic native_bus_calls.dbus_message_iter_get_basic
#define dbus_message_iter_get_element_type native_bus_calls.dbus_message_iter_get_element_type
#define dbus_message_iter_init native_bus_calls.dbus_message_iter_init
#define dbus_message_iter_init_append native_bus_calls.dbus_message_iter_init_append
#define dbus_message_iter_next native_bus_calls.dbus_message_iter_next
#define dbus_message_iter_open_container native_bus_calls.dbus_message_iter_open_container
#define dbus_message_iter_recurse native_bus_calls.dbus_message_iter_recurse
#define dbus_message_new_error native_bus_calls.dbus_message_new_error
#define dbus_message_new_method_call native_bus_calls.dbus_message_new_method_call
#define dbus_message_new_method_return native_bus_calls.dbus_message_new_method_return
#define dbus_message_new_signal native_bus_calls.dbus_message_new_signal
#define dbus_message_set_auto_start native_bus_calls.dbus_message_set_auto_start
#define dbus_message_set_no_reply native_bus_calls.dbus_message_set_no_reply
#define dbus_message_unref native_bus_calls.dbus_message_unref
#define dbus_pending_call_set_notify native_bus_calls.dbus_pending_call_set_notify
#define dbus_pending_call_steal_reply native_bus_calls.dbus_pending_call_steal_reply
#define dbus_pending_call_unref native_bus_calls.dbus_pending_call_unref
#define dbus_validate_utf8 native_bus_calls.dbus_validate_utf8
#endif

#endif
