/* The app begins again when a signal ends it. The same process does it, so the Dock, systemd and whoever waits for the
 * app see no end, and it costs nothing until then. Quit, log out and force quit never get here.
 *
 * A bundle of macOS is the exception: a process that becomes another program is lost to the system, which then gives
 * its number as -1 to window managers and to who reads the screen. A new process takes its place there.
 *
 * Nor does a trap of Blood, which tells the program nothing: it leaves with `_exit(101)`. The next start sees that and
 * brings back the same. Once Blood has a hook for traps, its issue 3904, that goes the way of the signals. */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "app_native.h"
#include <fcntl.h>
#include <pthread.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#ifdef __APPLE__
#include <CoreFoundation/CoreFoundation.h>
#include <crt_externs.h>
#include <mach-o/dyld.h>
#include <mach-o/ldsyms.h>
#include <spawn.h>
/* Where the program lies in memory. The addresses in a report count from here. */
#define PROGRAM (&_mh_execute_header)
#else
#include <sys/syscall.h>
extern const char __ehdr_start[] __attribute__((visibility("hidden")));
#define PROGRAM __ehdr_start
#endif

/* One that crashes again sooner than this would go on doing so. */
#define STEADY_S 30
/* A crash that hangs on its way out ends the app after this long. */
#define STUCK_S 5
#define MOST_ARGS 64

static const int FATAL[] = {SIGSEGV, SIGBUS, SIGILL, SIGFPE, SIGTRAP, SIGABRT};
#define FATALS (sizeof FATAL / sizeof FATAL[0])
static const int ENDING[] = {SIGTERM, SIGHUP, SIGINT};
#define ENDS (sizeof ENDING / sizeof ENDING[0])

static struct sigaction bloods[FATALS];
static char program[4096];
static char *arguments[MOST_ARGS + 3];
/* The last argument, which says how often. */
static char **how_often;
static bool is_second;
/* Whether the system knows this process as an app. */
static bool is_bundle;
static struct timespec since;
static char *report;
static char *build;
/* What tells the next start that this one did not quit. */
static char *left;
/* Where stderr goes, for the next start. */
static int errors = -1;
/* The process that may begin again, and not one that it forked. Its negative while it is on its way. */
static _Atomic int whose;
static _Atomic uintptr_t winner;

/* ---- From here on only what is allowed in a signal handler ---- */

enum who { FIRST, STILL, NOT_OURS };

/* The first thread that crashes has it. Others wait until the new program has taken their place. */
static enum who claim(void) {
    int me = (int)getpid(), was = me;
    if (atomic_compare_exchange_strong(&whose, &was, -me)) {
        atomic_store(&winner, (uintptr_t)pthread_self());
        (void)alarm(STUCK_S);
        return FIRST;
    }
    while (atomic_load(&whose) == -me) {
        if (atomic_load(&winner) == (uintptr_t)pthread_self()) return STILL;
        (void)pause();
    }
    return NOT_OURS;
}

static void put(int fd, const char *text, size_t len) {
    while (len > 0) {
        ssize_t n = write(fd, text, len);
        if (n <= 0) return;
        text += n;
        len -= (size_t)n;
    }
}

static void put_text(int fd, const char *text) { put(fd, text, strlen(text)); }

static void put_number(int fd, uint64_t n, uint64_t base) {
    char digits[20];
    size_t at = sizeof digits;
    do digits[--at] = "0123456789abcdef"[n % base]; while ((n /= base) > 0);
    put(fd, digits + at, sizeof digits - at);
}

static int open_report(void) {
    int fd = open(report, O_WRONLY | O_APPEND | O_CREAT | O_CLOEXEC, 0600);
    if (fd < 0) return fd;
    put_text(fd, "== ");
    put_text(fd, build);
    put_text(fd, ", unix time ");
    put_number(fd, (uint64_t)time(NULL), 10);
    put_text(fd, ", program at 0x");
    put_number(fd, (uint64_t)(uintptr_t)PROGRAM, 16);
    return fd;
}

/* Another program must not have the files of this one, its lock above all. */
static void close_later(void) {
#ifdef SYS_close_range
    if (syscall(SYS_close_range, 3u, ~0u, 4u /* CLOSE_RANGE_CLOEXEC */) == 0) return;
#endif
    for (int fd = 3, end = getdtablesize(); fd < end; fd++) (void)fcntl(fd, F_SETFD, FD_CLOEXEC);
}

/* Comes back when it cannot be done. `posix_spawn` without attributes is no more than a call of the kernel. */
static void take_over(void) {
#ifdef __APPLE__
    if (!is_bundle) return;
    /* The lock too, so that the new one finds it free. */
    for (int fd = 3, end = getdtablesize(); fd < end; fd++) (void)close(fd);
    pid_t next;
    if (posix_spawn(&next, program, NULL, NULL, arguments, *_NSGetEnviron()) == 0) _exit(0);
#endif
}

/* Comes back when it cannot be done. */
static void begin_again(void) {
    struct timespec now;
    if (is_second && clock_gettime(CLOCK_MONOTONIC, &now) == 0 && now.tv_sec - since.tv_sec < STEADY_S) *how_often = "twice";
    if (errors >= 0) (void)dup2(errors, STDERR_FILENO);
    close_later();
    (void)alarm(0);
    sigset_t none;
    sigemptyset(&none);
    (void)pthread_sigmask(SIG_SETMASK, &none, NULL);
    take_over();
    (void)execv(program, arguments);
    atomic_store(&whose, 0);
}

/* Names the signal and lets Blood write where it came from into the report. Blood then raises it once more. */
static void crashed(int signal, siginfo_t *info, void *context) {
    size_t i = 0;
    while (i + 1 < FATALS && FATAL[i] != signal) i++;
    enum who who = claim();
    if (who == FIRST) {
        int fd = open_report();
        if (fd >= 0) {
            put_text(fd, ", signal ");
            put_number(fd, (uint64_t)signal, 10);
            put_text(fd, "\n");
            (void)dup2(fd, STDERR_FILENO);
        }
        if ((bloods[i].sa_flags & SA_SIGINFO) != 0) bloods[i].sa_sigaction(signal, info, context);
    }
    if (who != NOT_OURS) begin_again();
    (void)sigaction(signal, &bloods[i], NULL);
    (void)raise(signal);
}

/* The end of the session and the like are no crash. Nor is `exit` by a library, when the display is gone. */
static void ended(void) {
    if (atomic_load(&whose) == (int)getpid() && left[0] != 0) (void)unlink(left);
}

static void told_to_end(int signal) {
    ended();
    (void)raise(signal);
}

/* ---- The start ---- */

static bool find_program(void) {
#ifdef __APPLE__
    uint32_t size = sizeof program;
    return _NSGetExecutablePath(program, &size) == 0;
#else
    ssize_t n = readlink("/proc/self/exe", program, sizeof program - 1);
    return n > 0 && (size_t)n < sizeof program - 1;
#endif
}

uint64_t phux_native_program(uint8_t *out, uint64_t cap) {
    if (!find_program()) return 0;
    uint64_t len = strlen(program);
    if (len <= cap) memcpy(out, program, len);
    return len;
}

int32_t phux_native_begin_again(const uint8_t *words, uint64_t len, uint32_t second) {
    if (len == 0 || words[len - 1] != 0) return NATIVE_ERR_INVALID_ARG;
    char *kept = malloc(len);
    if (kept == NULL || !find_program()) {
        free(kept);
        return NATIVE_ERR_FAILED;
    }
    is_bundle = strstr(program, ".app/Contents/MacOS/") != NULL;
    memcpy(kept, words, len);
    char *at = kept;
    size_t n = 0;
    arguments[n++] = program;
    for (size_t i = 0; at < kept + len; i++, at += strlen(at) + 1) {
        if (n > MOST_ARGS) return NATIVE_ERR_INVALID_ARG;
        if (i == 0) build = at;
        else if (i == 1) report = at;
        else if (i == 2) left = at;
        else arguments[n++] = at;
    }
    if (left == NULL) return NATIVE_ERR_INVALID_ARG;
    how_often = &arguments[n];
    arguments[n] = "once";
    is_second = second != 0;
    if (clock_gettime(CLOCK_MONOTONIC, &since) != 0) is_second = false;
    errors = fcntl(STDERR_FILENO, F_DUPFD_CLOEXEC, 3);
    atomic_store(&whose, (int)getpid());
    struct sigaction act = {.sa_sigaction = crashed, .sa_flags = (int)(SA_SIGINFO | SA_ONSTACK | SA_NODEFER)};
    sigemptyset(&act.sa_mask);
    for (size_t i = 0; i < FATALS; i++) (void)sigaction(FATAL[i], &act, &bloods[i]);
    struct sigaction end = {.sa_handler = told_to_end, .sa_flags = (int)(SA_RESETHAND | SA_NODEFER)};
    sigemptyset(&end.sa_mask);
    for (size_t i = 0; i < ENDS; i++) {
        /* `nohup` and a script that starts the app with `&` have it live on. */
        struct sigaction was;
        if (sigaction(ENDING[i], NULL, &was) == 0 && was.sa_handler != SIG_IGN) (void)sigaction(ENDING[i], &end, NULL);
    }
    (void)atexit(ended);
    return NATIVE_OK;
}

void phux_native_quits(void) { atomic_store(&whose, 0); }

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
