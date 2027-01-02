// Whom macOS charges for what a process does: what a person allowed for Ghostty counts for all that Ghostty started, and not for
// phux Server.app. A server that `phux` starts answers for itself, so that it has what it was allowed whoever started it. Linux has
// nothing of the kind.
#include <errno.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#ifdef __APPLE__
#include <crt_externs.h>
#include <dlfcn.h>
#include <mach-o/dyld.h>
#include <signal.h>
#include <spawn.h>
#include <unistd.h>

// Since macOS 10.14, and in no header.
typedef int (*Disclaims)(posix_spawnattr_t *, int);
typedef pid_t (*Charged)(pid_t);
#endif

// The process that is charged for this one. 0 when nobody knows.
int32_t phux_charged(int32_t pid) {
#ifdef __APPLE__
    Charged charged = (Charged)dlsym(RTLD_DEFAULT, "responsibility_get_pid_responsible_for_pid");
    int32_t is = charged == NULL ? 0 : charged(pid);
    return is > 0 ? is : 0;
#else
    (void)pid;
    return 0;
#endif
}

#ifdef __APPLE__
static int goes_on(char *program, char **argv) {
    Disclaims disclaims = (Disclaims)dlsym(RTLD_DEFAULT, "responsibility_spawnattrs_setdisclaim");
    if (disclaims == NULL) return ENOSYS;
    posix_spawnattr_t how;
    posix_spawn_file_actions_t files;
    int why = posix_spawnattr_init(&how);
    if (why != 0) return why;
    why = posix_spawn_file_actions_init(&files);
    if (why != 0) { posix_spawnattr_destroy(&how); return why; }
    // It stays the same process, and only these three go along: what else whoever asked for a server left open stays open no longer.
    for (int fd = 0; fd < 3 && why == 0; fd++) why = posix_spawn_file_actions_addinherit_np(&files, fd);
    if (why == 0) why = posix_spawnattr_setflags(&how, POSIX_SPAWN_SETEXEC | POSIX_SPAWN_CLOEXEC_DEFAULT);
    if (why == 0) why = disclaims(&how, 1);
    if (why == 0) why = posix_spawn(NULL, program, &files, &how, argv, *_NSGetEnviron());
    posix_spawn_file_actions_destroy(&files);
    posix_spawnattr_destroy(&how);
    return why;
}
#endif

// This process begins once more, without the argument `once`, and answers for itself from then on. It comes back only when there is
// nothing to do, with 0, or when that can't be done, with the error.
int32_t phux_answers_for_itself(const uint8_t *once, uint64_t len) {
#ifdef __APPLE__
    if (phux_charged(getpid()) == getpid()) return 0;
    char program[4096];
    uint32_t size = sizeof(program);
    if (_NSGetExecutablePath(program, &size) != 0) return ENAMETOOLONG;
    int count = *_NSGetArgc(), kept = 0;
    char **all = *_NSGetArgv(), **argv = calloc((size_t)count + 1, sizeof(char *));
    if (argv == NULL) return ENOMEM;
    for (int i = 0; i < count; i++) {
        if (strlen(all[i]) == len && memcmp(all[i], once, len) == 0) continue;
        argv[kept++] = all[i];
    }
    int why = kept == count ? EINVAL : goes_on(program, argv);
    free(argv);
    return why;
#else
    (void)once, (void)len;
    return 0;
#endif
}
