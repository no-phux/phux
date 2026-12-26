/* The app begins again when it crashes. The same process does it, so the Dock, systemd and whoever waits for the app
 * see no end, and it costs nothing until then. Quit, log out and force quit never get here.
 *
 * Blood tells a program nothing of a trap: it writes a line with `dprintf` and leaves with `_exit(TRAPPED)`. So this
 * file has the two that code of this program gets, and hands on everything else. They are hidden: libraries of the
 * system have the system's. (`blood_restore_abnormal_exit` would be the place, but the standard library has it too, and
 * the linker refuses two.) They go when Blood has a hook for traps, its issue 3904. */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include "app_native.h"
#include <fcntl.h>
#include <pthread.h>
#include <signal.h>
#include <stdarg.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#ifdef __APPLE__
#include <CoreFoundation/CoreFoundation.h>
#include <mach-o/dyld.h>
#include <mach-o/ldsyms.h>
/* Where the program lies in memory. The addresses in a report count from here. */
#define PROGRAM (&_mh_execute_header)
#else
#include <sys/syscall.h>
extern const char __ehdr_start[] __attribute__((visibility("hidden")));
#define PROGRAM __ehdr_start
#endif

/* What Blood ends a program with for a trap. */
#define TRAPPED 101
/* One that crashes again sooner than this would go on doing so. */
#define STEADY_S 30
/* A crash that hangs on its way out ends the app after this long. */
#define STUCK_S 5
#define MOST_ARGS 64

static const int FATAL[] = {SIGSEGV, SIGBUS, SIGILL, SIGFPE, SIGTRAP, SIGABRT};
#define FATALS (sizeof FATAL / sizeof FATAL[0])

static struct sigaction bloods[FATALS];
static char program[4096];
static char *arguments[MOST_ARGS + 3];
/* The last argument, which says how often. */
static char **how_often;
static bool is_second;
static struct timespec since;
static char *report;
static char *build;
/* What Blood said of the trap of this thread. */
static _Thread_local char trap[1024];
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
    (void)execv(program, arguments);
    atomic_store(&whose, 0);
}

#define OF_THIS_PROGRAM __attribute__((visibility("hidden")))

OF_THIS_PROGRAM int dprintf(int fd, const char *format, ...) {
    va_list args, again;
    va_start(args, format);
    va_copy(again, args);
    int n = vdprintf(fd, format, args);
    char line[sizeof trap];
    if (fd == STDERR_FILENO && vsnprintf(line, sizeof line, format, again) > 0 && strncmp(line, "blood trap:", 11) == 0)
        memcpy(trap, line, sizeof trap);
    va_end(again);
    va_end(args);
    return n;
}

OF_THIS_PROGRAM void _exit(int status) {
    if (status == TRAPPED && trap[0] != 0 && claim() == FIRST) {
        int fd = open_report();
        if (fd >= 0) {
            put_text(fd, "\n");
            put_text(fd, trap);
        }
        begin_again();
    }
    _Exit(status);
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

int32_t phux_native_begin_again(const uint8_t *words, uint64_t len, uint32_t second) {
    if (len == 0 || words[len - 1] != 0) return NATIVE_ERR_INVALID_ARG;
    char *kept = malloc(len);
    if (kept == NULL || !find_program()) {
        free(kept);
        return NATIVE_ERR_FAILED;
    }
    memcpy(kept, words, len);
    char *at = kept;
    size_t n = 0;
    arguments[n++] = program;
    for (size_t i = 0; at < kept + len; i++, at += strlen(at) + 1) {
        if (n > MOST_ARGS) return NATIVE_ERR_INVALID_ARG;
        if (i == 0) build = at;
        else if (i == 1) report = at;
        else arguments[n++] = at;
    }
    if (report == NULL) return NATIVE_ERR_INVALID_ARG;
    how_often = &arguments[n];
    arguments[n] = "once";
    is_second = second != 0;
    if (clock_gettime(CLOCK_MONOTONIC, &since) != 0) is_second = false;
    errors = fcntl(STDERR_FILENO, F_DUPFD_CLOEXEC, 3);
    atomic_store(&whose, (int)getpid());
    struct sigaction act = {.sa_sigaction = crashed, .sa_flags = (int)(SA_SIGINFO | SA_ONSTACK | SA_NODEFER)};
    sigemptyset(&act.sa_mask);
    for (size_t i = 0; i < FATALS; i++) (void)sigaction(FATAL[i], &act, &bloods[i]);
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
