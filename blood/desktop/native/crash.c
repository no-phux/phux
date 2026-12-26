/* The app begins again when it crashes. The same process does it, so the Dock, systemd and whoever waits for the
 * app see no end, and it costs nothing until then. What ends the app from outside (quit, log out, force quit) never
 * gets here. Blood has no call for a trap: it leaves by `_exit` with TRAPPED, which this file has instead of the
 * system's. That can go once Blood gives a program the word first. */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "app_native.h"
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#ifdef __APPLE__
#include <CoreFoundation/CoreFoundation.h>
#include <mach-o/dyld.h>
#else
#include <sys/syscall.h>
#endif

#define TRAPPED 101
/* One that crashes again sooner than this would go on doing so. */
#define STEADY_S 30
#define MOST_ARGS 64

static const int FATAL[] = {SIGSEGV, SIGBUS, SIGILL, SIGFPE, SIGTRAP, SIGABRT};
#define FATALS (sizeof FATAL / sizeof FATAL[0])

static char program[4096];
static char *arguments[MOST_ARGS + 3];
/* The last argument, which says how often. */
static char **how_often;
static bool is_second;
static struct timespec since;
/* The process that may begin again: not one that it forked. 0 once it is on its way. */
static _Atomic int whose;

/* Another program must not have the files of this one, its lock above all. */
static void close_later(void) {
#ifdef SYS_close_range
    if (syscall(SYS_close_range, 3u, ~0u, 4u /* CLOSE_RANGE_CLOEXEC */) == 0) return;
#endif
    for (int fd = 3, end = getdtablesize(); fd < end; fd++) (void)fcntl(fd, F_SETFD, FD_CLOEXEC);
}

/* Only what is allowed in a signal handler. Comes back when it cannot be done. */
static void begin_again(void) {
    int me = (int)getpid();
    if (!atomic_compare_exchange_strong(&whose, &me, 0)) return;
    struct timespec now;
    if (is_second && clock_gettime(CLOCK_MONOTONIC, &now) == 0 && now.tv_sec - since.tv_sec < STEADY_S) *how_often = "twice";
    close_later();
    sigset_t none;
    sigemptyset(&none);
    (void)sigprocmask(SIG_SETMASK, &none, NULL);
    (void)execv(program, arguments);
}

static void crashed(int signal) {
    begin_again();
    /* The handler is gone by now, so this ends the app as it would have. */
    (void)raise(signal);
}

void _exit(int status) {
    if (status == TRAPPED) begin_again();
    _Exit(status);
}

static bool find_program(void) {
#ifdef __APPLE__
    uint32_t size = sizeof program;
    return _NSGetExecutablePath(program, &size) == 0;
#else
    ssize_t n = readlink("/proc/self/exe", program, sizeof program - 1);
    return n > 0 && (size_t)n < sizeof program - 1;
#endif
}

int32_t phux_native_begin_again(const uint8_t *args, uint64_t len, uint32_t second) {
    if (len > 0 && args[len - 1] != 0) return NATIVE_ERR_INVALID_ARG;
    char *kept = malloc(len + 1);
    if (kept == NULL || !find_program()) {
        free(kept);
        return NATIVE_ERR_FAILED;
    }
    memcpy(kept, args, len);
    size_t n = 0;
    arguments[n++] = program;
    for (char *at = kept; at < kept + len; at += strlen(at) + 1) {
        if (n > MOST_ARGS) return NATIVE_ERR_INVALID_ARG;
        arguments[n++] = at;
    }
    how_often = &arguments[n];
    arguments[n] = "once";
    is_second = second != 0;
    if (clock_gettime(CLOCK_MONOTONIC, &since) != 0) is_second = false;
    struct sigaction act = {.sa_handler = crashed, .sa_flags = (int)(SA_ONSTACK | SA_RESETHAND | SA_NODEFER)};
    sigemptyset(&act.sa_mask);
    for (size_t i = 0; i < FATALS; i++) (void)sigaction(FATAL[i], &act, NULL);
    atomic_store(&whose, (int)getpid());
    return NATIVE_OK;
}

#ifdef __APPLE__
void phux_native_tell(const uint8_t *title, uint64_t title_len, const uint8_t *text, uint64_t text_len) {
    CFStringRef head = CFStringCreateWithBytes(NULL, title, (CFIndex)title_len, kCFStringEncodingUTF8, false);
    CFStringRef body = CFStringCreateWithBytes(NULL, text, (CFIndex)text_len, kCFStringEncodingUTF8, false);
    if (head != NULL && body != NULL)
        (void)CFUserNotificationDisplayNotice(0, kCFUserNotificationStopAlertLevel, NULL, NULL, NULL, head, body, NULL);
    if (head != NULL) CFRelease(head);
    if (body != NULL) CFRelease(body);
}
#endif
