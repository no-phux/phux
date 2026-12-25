/* The events for `poll_app_event`, and what the app waits for besides its windows. */
#ifndef PHUX_NATIVE_EVENTS_LINUX_H
#define PHUX_NATIVE_EVENTS_LINUX_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

void native_push_event(char kind, const char *const *texts, size_t n);

/* Has phux_native_app_wake_fd be readable when `fd` is. */
void native_watch(int fd);

/* The path of a file URL, for the caller to free, or NULL. */
char *native_path_of(const char *url);

/* Read what has come, and make events of it. */
void native_read_bus(void);
void native_read_x11(void);

#endif
