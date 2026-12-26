/* Native tests of a crash and of what is none. This program is the app: it is started again with what it was told. */
#include "app_native.h"
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

#define AGAIN 7
static int g_failed = 0;
static char report[] = "crash-report-XXXXXX";
static const char DOOR[] = "crash-door";

static void arm(const char *what) {
    char words[256];
    int len = snprintf(words, sizeof words, "test 1%c%s%c%s%c%s%c", 0, report, 0, DOOR, 0, what, 0);
    if (phux_native_begin_again((const uint8_t *)words, (uint64_t)len, 0) != NATIVE_OK) exit(90);
}

static void at_quit(void) { (void)raise(SIGSEGV); }

static void failed_exec(int status) {
    pid_t child = fork();
    if (child == 0) {
        execl("/nonexistent/program", "program", (char *)NULL);
        _exit(status);
    }
    int how = 0;
    waitpid(child, &how, 0);
    exit(WIFEXITED(how) && WEXITSTATUS(how) == status ? 0 : 91);
}

static void act(const char *what) {
    if (strcmp(what, "nohup") == 0) (void)signal(SIGHUP, SIG_IGN);
    arm(what);
    if (strcmp(what, "quit") == 0) exit(0);
    if (strcmp(what, "leave") == 0) _exit(3);
    if (strcmp(what, "child") == 0) failed_exec(127);
    if (strcmp(what, "after quit") == 0) {
        phux_native_quits();
        atexit(at_quit);
        exit(0);
    }
    /* As Blood does for a trap. */
    if (strcmp(what, "trap") == 0) _exit(101);
    if (strcmp(what, "end") == 0) (void)raise(SIGTERM);
    /* The next app has made a door of its own when this one is gone. */
    if (strcmp(what, "end late") == 0) {
        phux_native_quits();
        (void)raise(SIGTERM);
    }
    if (strcmp(what, "nohup") == 0) {
        (void)raise(SIGHUP);
        exit(0);
    }
    if (strcmp(what, "signal") == 0) (void)raise(SIGSEGV);
    if (strcmp(what, "abort") == 0) abort();
    exit(92);
}

/* `stays`: the next start sees that this one did not quit. */
static void check(const char *what, int wanted, bool stays) {
    FILE *door = fopen(DOOR, "w");
    if (door != NULL) fclose(door);
    pid_t child = fork();
    if (child == 0) {
        if (freopen("/dev/null", "w", stderr) == NULL) exit(93);
        execl("/proc/self/exe", "crash", "do", report, what, (char *)NULL);
        exit(94);
    }
    int how = 0;
    waitpid(child, &how, 0);
    int got = WIFEXITED(how) ? WEXITSTATUS(how) : -WTERMSIG(how);
    bool is_left = access(DOOR, F_OK) == 0;
    (void)unlink(DOOR);
    if (got == wanted && is_left == stays) return;
    g_failed++;
    fprintf(stderr, "%s: %d, not %d; left: %d\n", what, got, wanted, is_left);
}

static void check_report(void) {
    char text[4096] = {0};
    FILE *file = fopen(report, "r");
    if (file == NULL || fread(text, 1, sizeof text - 1, file) == 0 || strstr(text, "== test 1, unix time ") != text ||
        strstr(text, ", signal 11\n") == NULL || strstr(text, ", signal 6\n") == NULL) {
        g_failed++;
        fprintf(stderr, "the report is: %s\n", text);
    }
    if (file != NULL) fclose(file);
}

int main(int argc, char **argv) {
    if (argc == 3 && strcmp(argv[2], "once") == 0) return AGAIN;
    if (argc == 4 && strcmp(argv[1], "do") == 0) {
        memcpy(report, argv[2], sizeof report);
        act(argv[3]);
    }
    int fd = mkstemp(report);
    if (fd < 0) return 95;
    close(fd);
    check("quit", 0, false);
    check("end", -SIGTERM, false);
    check("end late", -SIGTERM, true);
    check("nohup", 0, false);
    check("leave", 3, true);
    check("child", 0, false);
    check("after quit", -SIGSEGV, true);
    check("trap", 101, true);
    check("signal", AGAIN, true);
    check("abort", AGAIN, true);
    check_report();
    unlink(report);
    if (g_failed == 0) puts("ok");
    return g_failed == 0 ? 0 : 1;
}
