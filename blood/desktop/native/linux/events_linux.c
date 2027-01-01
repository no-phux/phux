/* The queue of events, and the one descriptor that the app waits for. See ../app_native.h. */
#define _GNU_SOURCE /* program_invocation_short_name */
#include "events_linux.h"
#include "bus_linux.h"
#include "ui_linux_tap.h"

#include <errno.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <unistd.h>

/* A screen reader says this for the app. Without it that is the program's file name. */
static char g_app_name[] = "Phux Blood";

typedef struct Event { struct Event *next; size_t len; uint8_t bytes[]; } Event;
static Event *g_events = NULL;
/* What is waited for: `g_full`, which is readable from the first event until the app has found none, the bus, and X11. */
static int g_wake = -1, g_full = -1;

void native_push_event(char kind, const char *const *texts, size_t n) {
    size_t len = 1;
    for (size_t i = 0; i < n; i++) len += strlen(texts[i]) + 1;
    Event *ev = malloc(sizeof *ev + len);
    if (ev == NULL) return;
    *ev = (Event){ .len = len };
    uint8_t *at = ev->bytes;
    *at++ = (uint8_t)kind;
    for (size_t i = 0; i < n; i++) at = (uint8_t *)stpcpy((char *)at, texts[i]) + 1;
    size_t before = 0;
    Event **end = &g_events;
    while (*end != NULL) { end = &(*end)->next; before++; }
    *end = ev;
    (void)eventfd_write(g_full, 1);
    if (before < NATIVE_APP_EVENT_CAP) return;
    Event *oldest = g_events;
    g_events = oldest->next;
    free(oldest);
}

void native_watch(int fd) {
    if (g_wake < 0) g_wake = epoll_create1(EPOLL_CLOEXEC);
    (void)epoll_ctl(g_wake, EPOLL_CTL_ADD, fd, &(struct epoll_event){ .events = EPOLLIN });
}

int32_t phux_native_app_start(void) {
    program_invocation_short_name = g_app_name;
    if (g_full < 0) {
        g_full = eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK);
        native_watch(g_full);
    }
    native_tap_windows();
#ifdef NATIVE_HAS_BUS
    native_bus_start();
#endif
    return NATIVE_OK;
}

int32_t phux_native_app_wake_fd(void) { return g_wake; }

uint64_t phux_native_app_event_len(void) {
    if (g_events == NULL) {
        eventfd_t none;
        (void)eventfd_read(g_full, &none);
#ifdef NATIVE_HAS_BUS
        native_read_bus();
#endif
        native_read_x11();
    }
    return g_events != NULL ? (uint64_t)g_events->len : 0;
}

uint64_t phux_native_app_event_take(uint8_t *out, uint64_t cap) {
    Event *head = g_events;
    if (head == NULL || out == NULL || head->len > cap) return 0;
    uint64_t len = (uint64_t)head->len;
    memcpy(out, head->bytes, head->len);
    g_events = head->next;
    free(head);
    return len;
}

static int hex(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    c = (char)(c | 32);
    return c >= 'a' && c <= 'f' ? c - 'a' + 10 : -1;
}

char *native_path_of(const char *url) {
    if (strncmp(url, "file://", 7) != 0) return NULL;
    url = strchr(url + 7, '/');
    char *path = url != NULL ? malloc(strlen(url) + 1) : NULL;
    if (path == NULL) return NULL;
    char *at = path;
    while (*url != 0) {
        int high = *url == '%' ? hex(url[1]) : -1;
        int low = high >= 0 ? hex(url[2]) : -1;
        *at++ = low >= 0 ? (char)(high * 16 + low) : *url;
        url += low >= 0 ? 3 : 1;
    }
    *at = 0;
    if (memchr(path, 0, (size_t)(at - path)) == NULL) return path;
    free(path);
    return NULL;
}
