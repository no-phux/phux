// What Blood has no call for: a program in a terminal of its own, and a descriptor that is passed on. The same
// source is for macOS. Every function gives -1 and errno when it fails.
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#if defined(__APPLE__) && !defined(_DARWIN_C_SOURCE)
#define _DARWIN_C_SOURCE
#endif
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <termios.h>
#include <unistd.h>
#ifdef __linux__
#include <linux/futex.h>
#include <sched.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/syscall.h>
#else
#include <sys/event.h>
#endif

int phux_resize(int fd, uint32_t cols, uint32_t rows, uint32_t width, uint32_t height) {
    struct winsize w = {(unsigned short)rows, (unsigned short)cols, (unsigned short)width, (unsigned short)height};
    return ioctl(fd, TIOCSWINSZ, &w);
}

static int keep_to_us(int fd) { return fcntl(fd, F_SETFD, FD_CLOEXEC); }

#ifdef __linux__
#define OURS O_CLOEXEC
static int open_pipe(int *ends) { return pipe2(ends, O_CLOEXEC | O_NONBLOCK); }
#else
#define OURS 0
static int open_pipe(int *ends) {
    return pipe(ends) == 0 && keep_to_us(ends[0]) == 0 && keep_to_us(ends[1]) == 0 ? fcntl(ends[0], F_SETFL, O_NONBLOCK) : -1;
}
#endif

static void close_both(int a, int b) {
    int why = errno;
    if (a >= 0) close(a);
    if (b >= 0) close(b);
    errno = why;
}

static int open_terminal(int *master, int *slave, uint32_t cols, uint32_t rows, uint32_t width, uint32_t height) {
    *slave = -1;
    *master = posix_openpt(O_RDWR | O_NOCTTY | OURS);
    if (*master < 0) return -1;
    char *name;
    if (keep_to_us(*master) == 0 && grantpt(*master) == 0 && unlockpt(*master) == 0 && (name = ptsname(*master)) != NULL &&
        (*slave = open(name, O_RDWR | O_NOCTTY | O_CLOEXEC)) >= 0 && phux_resize(*slave, cols, rows, width, height) == 0 &&
        fcntl(*master, F_SETFL, O_NONBLOCK) == 0)
        return 0;
    close_both(*master, *slave);
    return -1;
}

// The strings in a list, each with its 0, as what exec takes.
static char **strings(const uint8_t *list, uint64_t len) {
    uint64_t count = 0, n = 0;
    for (uint64_t i = 0; i < len; i++) count += list[i] == 0;
    char **all = calloc(count + 1, sizeof *all);
    for (uint64_t at = 0; all != NULL && n < count; at += strlen(all[n++]) + 1) all[n] = (char *)(uintptr_t)(list + at);
    return all;
}

// From here to the exec only what a signal handler may do.
struct plan { char **argv, **env, **folders; const char *path; char *file; int strict, slave, said, in, out, err, go, private; };

static _Noreturn void failed(int said, int32_t stage) {
    int32_t what[2] = {stage, errno};
    (void)!write(said, what, sizeof what);
    _exit(127);
}

static void as_at_first(void) {
    struct sigaction usual;
    memset(&usual, 0, sizeof usual);
    usual.sa_handler = SIG_DFL;
    for (int s = 1; s < NSIG; s++) sigaction(s, &usual, NULL);
    sigset_t none;
    sigemptyset(&none);
    sigprocmask(SIG_SETMASK, &none, NULL);
}

#ifdef __linux__
// For a Linux before 5.9, or a sandbox that refuses `close_range`. opendir may not be used here, as it allocates.
static void close_each(int from) {
    static char names[4096] __attribute__((aligned(8)));
    struct { uint64_t inode; int64_t next; uint16_t len; uint8_t type; } head;
    int list = open("/proc/self/fd", O_RDONLY | O_DIRECTORY | O_CLOEXEC);
    long n = -1;
    while (list >= 0 && (n = syscall(SYS_getdents64, list, names, sizeof names)) > 0)
        for (long at = 0; at < n; at += head.len) {
            memcpy(&head, names + at, sizeof head);
            int fd = 0;
            for (char *c = names + at + 19; *c >= '0' && *c <= '9'; c++) fd = fd * 10 + (*c - '0');
            if (fd >= from && fd != list) close(fd);
        }
    if (list >= from) close(list);
    if (n == 0) return;
    // Without /proc: as many as a process can have, where nobody raised that.
    struct rlimit most = {0, 1 << 20};
    getrlimit(RLIMIT_NOFILE, &most);
    for (int fd = from, end = most.rlim_max < 1 << 20 ? (int)most.rlim_max : 1 << 20; fd < end; fd++) close(fd);
}
static int may_go, is_there, goes_without;
// For a test: 1 is a system that makes no thread, 2 one without `close_range` as well.
void phux_goes_without(int what) { goes_without = what; }
static int holds(void *none) {
    (void)none;
    while (__atomic_load_n(&may_go, __ATOMIC_ACQUIRE) == 0) syscall(SYS_futex, &may_go, FUTEX_WAIT, 0, NULL, NULL, 0);
    return 0;
}
// Linux gives a child a table as large as that of the server, hundreds of kilobytes with a thousand terminals. Only
// a table that two share is made anew, so somebody shares it for a moment. That is a thread and no process: whoever
// ends the child at any moment ends it too, and nobody is left who holds the locks of the server. It has no pthread,
// as nothing but plain calls is allowed between fork and exec. Without it the whole table is copied: so it always
// is with musl, whose `clone` makes no threads.
static void drop_descriptors(int from) {
    static char stack[8192] __attribute__((aligned(16)));
    int flags = CLONE_FILES | CLONE_VM | CLONE_SIGHAND | CLONE_THREAD | CLONE_PARENT_SETTID | CLONE_CHILD_CLEARTID;
    int other = goes_without > 0 ? -1 : clone(holds, stack + sizeof stack, flags, NULL, &is_there, NULL, &is_there);
    if (goes_without > 1 || syscall(SYS_close_range, from, ~0U, 2 /* CLOSE_RANGE_UNSHARE */) != 0) close_each(from);
    if (other < 0) return;
    __atomic_store_n(&may_go, 1, __ATOMIC_RELEASE);
    syscall(SYS_futex, &may_go, FUTEX_WAKE, 1, NULL, NULL, 0);
    // Both have one errno. The system empties this when the thread has run its last.
    for (int n; (n = __atomic_load_n(&is_there, __ATOMIC_ACQUIRE)) != 0;) syscall(SYS_futex, &is_there, FUTEX_WAIT, n, NULL, NULL, 0);
}
#else
void phux_goes_without(int what) { (void)what; }
static void drop_descriptors(int from) { for (int fd = from, end = getdtablesize(); fd < end && fd < 65536; fd++) close(fd); }
#endif

// As execvp, in the PATH that the program gets.
static void become(struct plan *p) {
    char *name = p->argv[0];
    if (strchr(name, '/') != NULL) { execve(name, p->argv, p->env); return; }
    int denied = 0;
    for (const char *dir = p->path, *end; dir != NULL; dir = end == NULL ? NULL : end + 1) {
        end = strchr(dir, ':');
        size_t len = end == NULL ? strlen(dir) : (size_t)(end - dir);
        memcpy(p->file, dir, len);
        if (len != 0) p->file[len++] = '/';
        strcpy(p->file + len, name);
        execve(p->file, p->argv, p->env);
        if (errno == EACCES) denied = 1;
        else if (errno != ENOENT && errno != ENOTDIR && errno != ELOOP && errno != ENAMETOOLONG && errno != ESTALE) return;
    }
    errno = denied ? EACCES : ENOENT;
}

static _Noreturn void child(struct plan *p) {
    int said = fcntl(p->said, F_DUPFD, 4);
    if (said < 0) failed(p->said, 3);
    int slave = fcntl(p->slave, F_DUPFD, 4);
    if (slave < 0) failed(said, 3);
    for (int fd = 0; fd < 3; fd++) if (dup2(slave, fd) < 0) failed(said, 3);
    if (dup2(said, 3) < 0 || keep_to_us(3) < 0) failed(said, 3);
    drop_descriptors(4);
    as_at_first();
    if (setsid() < 0 || ioctl(0, TIOCSCTTY, 0) < 0) failed(3, 3);
    int there = 0;
    for (char **dir = p->folders; *dir != NULL && !there; dir++) {
        there = chdir(*dir) == 0;
        if (!there && p->strict) failed(3, 1);
    }
    become(p);
    failed(3, 2);
}

// The strings of a plan: `argv`, `env` and `folders` have a 0 after each.
struct texts { const uint8_t *argv; uint64_t argv_len; const uint8_t *env; uint64_t env_len; const uint8_t *folders; uint64_t folders_len; };

// The child, or -1.
static pid_t begin(struct plan *p, struct texts t, void (*child)(struct plan *)) {
    p->argv = strings(t.argv, t.argv_len), p->env = strings(t.env, t.env_len), p->folders = strings(t.folders, t.folders_len);
    p->path = "/usr/bin:/bin", p->file = NULL;
    for (char **e = p->env; e != NULL && *e != NULL; e++) if (strncmp(*e, "PATH=", 5) == 0) p->path = *e + 5;
    if (p->argv != NULL && p->argv[0] != NULL) p->file = malloc(strlen(p->path) + strlen(p->argv[0]) + 2);
    pid_t pid = -1;
    errno = ENOMEM;
    if (p->file != NULL && p->env != NULL && p->folders != NULL) {
        sigset_t all, had;
        sigfillset(&all);
        // No handler of the server may run in the child.
        pthread_sigmask(SIG_SETMASK, &all, &had);
        pid = fork();
        if (pid == 0) child(p);
        int why = errno;
        pthread_sigmask(SIG_SETMASK, &had, NULL);
        errno = why;
    }
    int why = errno;
    free(p->argv), free(p->env), free(p->folders), free(p->file);
    errno = why;
    return pid;
}

// Starts a program. It runs in the first folder that it can enter, and with `strict` in the first or not at all.
// `said` ends when the program is there; before that it has where it failed (1 the folder, 2 the program, 3 the
// terminal) and errno.
int phux_start(const uint8_t *argv, uint64_t argv_len, const uint8_t *env, uint64_t env_len, const uint8_t *folders,
               uint64_t folders_len, int32_t strict, uint32_t cols, uint32_t rows, uint32_t width, uint32_t height,
               int32_t *fd, int32_t *pid, int32_t *said) {
    int master, slave, pipes[2];
    if (open_terminal(&master, &slave, cols, rows, width, height) < 0) return -1;
    if (open_pipe(pipes) < 0) { close_both(master, slave); return -1; }
    struct plan p = {.strict = strict, .slave = slave, .said = pipes[1]};
    *pid = begin(&p, (struct texts){argv, argv_len, env, env_len, folders, folders_len}, child);
    close_both(slave, pipes[1]);
    *fd = master, *said = pipes[0];
    if (*pid > 0) return 0;
    close_both(master, pipes[0]);
    return -1;
}

static _Noreturn void beside(struct plan *p) {
    setpgid(0, 0);
    int none = open("/dev/null", O_RDWR);
    int from[5] = {p->in < 0 ? none : p->in, p->out < 0 ? none : p->out, p->err < 0 ? none : p->err, p->said, p->go};
    for (int i = 0; i < 5; i++) if ((from[i] = fcntl(from[i], F_DUPFD, 5)) < 0) failed(p->said, 3);
    for (int i = 0; i < 5; i++) if (dup2(from[i], i) < 0) failed(from[3], 3);
    if (keep_to_us(3) < 0 || keep_to_us(4) < 0 || fcntl(4, F_SETFL, 0) < 0) failed(3, 3);
    drop_descriptors(5);
    as_at_first();
#ifdef __linux__
    if (p->strict) prctl(PR_SET_PDEATHSIG, SIGTERM);
#endif
    if (p->private) umask(077);
    char byte;
    ssize_t n;
    do n = read(4, &byte, 1); while (n < 0 && errno == EINTR);
    if (n != 1) _exit(127);
    if (p->folders[0] != NULL && chdir(p->folders[0]) < 0) failed(3, 1);
    become(p);
    failed(3, 2);
}

// Starts a program without a terminal, the leader of a group of its own. It reads from `in` and writes to `out` and
// `err`: where they are -1 it reads nothing and writes nowhere. It begins once there is a byte in `go`, and never when that is closed without one. A `bound` one
// is asked to end when the thread that started it is gone (Linux). Nobody else can read the files that a `private` one
// makes. `said` is as above.
int phux_beside(const uint8_t *argv, uint64_t argv_len, const uint8_t *env, uint64_t env_len, const uint8_t *folder,
                uint64_t folder_len, int32_t in, int32_t out, int32_t err, int32_t bound, int32_t private, int32_t *pid, int32_t *go, int32_t *said) {
    int goes[2], says[2];
    if (open_pipe(goes) < 0) return -1;
    if (open_pipe(says) < 0) { close_both(goes[0], goes[1]); return -1; }
    struct plan p = {.strict = bound, .private = private, .said = says[1], .in = in, .out = out, .err = err, .go = goes[0]};
    *pid = begin(&p, (struct texts){argv, argv_len, env, env_len, folder, folder_len}, beside);
    if (*pid > 0) setpgid(*pid, *pid);
    close_both(goes[0], says[1]);
    *go = goes[1], *said = says[0];
    if (*pid > 0) return 0;
    close_both(goes[1], says[0]);
    return -1;
}

// A pipe whose reading end does not wait, and whose writing end does, as programs expect it.
int phux_pipe(int32_t *from, int32_t *to) {
    int ends[2];
    if (open_pipe(ends) < 0) return -1;
    if (fcntl(ends[1], F_SETFL, 0) < 0) { close_both(ends[0], ends[1]); return -1; }
    *from = ends[0], *to = ends[1];
    return 0;
}

// A descriptor that can be read once this process has ended, whoever started it.
int phux_watch(int32_t pid) {
#ifdef __linux__
    return (int)syscall(SYS_pidfd_open, pid, 0);
#else
    int queue = kqueue();
    struct kevent ends;
    EV_SET(&ends, pid, EVFILT_PROC, EV_ADD | EV_ONESHOT, NOTE_EXIT, 0, NULL);
    if (queue < 0) return -1;
    if (keep_to_us(queue) == 0 && kevent(queue, &ends, 1, NULL, 0, NULL) == 0) return queue;
    close_both(queue, -1);
    return -1;
#endif
}

// How a child ended: its status, or 256 and the signal. EAGAIN while it runs, ECHILD when it is not ours.
int phux_ended(int32_t pid) {
    int st, r;
    do r = waitpid(pid, &st, WNOHANG); while (r < 0 && errno == EINTR);
    if (r == 0) errno = EAGAIN;
    if (r <= 0) return -1;
    return WIFEXITED(st) ? WEXITSTATUS(st) : 256 + WTERMSIG(st);
}

// Whether this process was started to let that signal pass, as `nohup` does.
int phux_ignores(int signal) {
    struct sigaction now;
    return sigaction(signal, NULL, &now) == 0 && now.sa_handler == SIG_IGN;
}

// How the program reads: 1 whole lines, 2 a return ends a line too, 4 what is typed is not shown.
int phux_reads(int fd) {
    struct termios t;
    if (tcgetattr(fd, &t) < 0) return -1;
    return ((t.c_lflag & ICANON) ? 1 : 0) | ((t.c_iflag & ICRNL) && !(t.c_iflag & IGNCR) ? 2 : 0) | ((t.c_lflag & ECHO) ? 0 : 4);
}

// The longest line that fits while a program reads whole lines.
int phux_longest_line(int fd) {
#ifdef __linux__
    long least = 4096;
#else
    long least = 255;
#endif
    long most = fpathconf(fd, _PC_MAX_CANON);
    return (int)(most > least ? most : least);
}

// Writing to one that is gone must not end the server with SIGPIPE.
#ifdef __linux__
#define QUIET MSG_NOSIGNAL
static int is_quiet(int sock) { (void)sock; return 1; }
#else
#define QUIET 0
static int is_quiet(int sock) {
    int is = 0, on = 1;
    socklen_t len = sizeof is;
    if (getsockopt(sock, SOL_SOCKET, SO_NOSIGPIPE, &is, &len) == 0 && is) return 1;
    if (setsockopt(sock, SOL_SOCKET, SO_NOSIGPIPE, &on, sizeof on) == 0) return 1;
    // So macOS says that the other end is closed.
    if (errno == EINVAL) errno = EPIPE;
    return 0;
}
#endif

static ssize_t pass(int sock, int *fd, int out) {
    char byte = 'f';
    struct iovec io = {&byte, 1};
    union { char buf[CMSG_SPACE(sizeof(int))]; struct cmsghdr align; } room;
    memset(&room, 0, sizeof room);
    struct msghdr m = {0};
    m.msg_iov = &io, m.msg_iovlen = 1, m.msg_control = room.buf, m.msg_controllen = sizeof room.buf;
    struct cmsghdr *c = CMSG_FIRSTHDR(&m);
    ssize_t n;
    if (out) {
        c->cmsg_level = SOL_SOCKET, c->cmsg_type = SCM_RIGHTS, c->cmsg_len = CMSG_LEN(sizeof(int));
        memcpy(CMSG_DATA(c), fd, sizeof(int));
        if (!is_quiet(sock)) return -1;
        do n = sendmsg(sock, &m, QUIET); while (n < 0 && errno == EINTR);
        return n;
    }
    do n = recvmsg(sock, &m, 0); while (n < 0 && errno == EINTR);
    c = n == 1 ? CMSG_FIRSTHDR(&m) : NULL;
    if (c == NULL || c->cmsg_level != SOL_SOCKET || c->cmsg_type != SCM_RIGHTS) { if (n >= 0) errno = n == 0 ? EPIPE : EPROTO; return -1; }
    memcpy(fd, CMSG_DATA(c), sizeof(int));
    return keep_to_us(*fd);
}
// A descriptor over a Unix socket, with one byte. EAGAIN on a socket that does not wait.
int phux_send_fd(int sock, int fd) { return pass(sock, &fd, 1) == 1 ? 0 : -1; }
int phux_recv_fd(int sock) { int fd = -1; return pass(sock, &fd, 0) < 0 ? -1 : fd; }

// Where a helper's own ends of the two sockets go: 0 and 1. With no second one nobody hears what it prints. Nothing else of the server is open in it but 2.
static _Noreturn void helper(char **argv, int words, int hands) {
    words = fcntl(words, F_DUPFD, 3), hands = hands < 0 ? open("/dev/null", O_WRONLY | O_CLOEXEC) : fcntl(hands, F_DUPFD, 3);
    if (words < 0 || hands < 0 || dup2(words, 0) < 0 || dup2(hands, 1) < 0) _exit(127);
    drop_descriptors(3);
    as_at_first();
    // A Ctrl-C in the terminal of the server is for the server, which then ends this one.
    setsid();
    execv(argv[0], argv);
    _exit(127);
}

// Starts a program that talks with the server over two sockets, or one if `hands` is below 0. `argv` has a 0 after each string.
int phux_start_helper(const uint8_t *argv, uint64_t len, int32_t words, int32_t hands) {
    char **all = strings(argv, len);
    if (all == NULL || all[0] == NULL) { free(all); errno = EINVAL; return -1; }
    sigset_t every, had;
    sigfillset(&every);
    pthread_sigmask(SIG_SETMASK, &every, &had);
    int pid = fork();
    if (pid == 0) helper(all, words, hands);
    int why = errno;
    pthread_sigmask(SIG_SETMASK, &had, NULL);
    free(all);
    errno = why;
    return pid;
}

// A descriptor with its number in 8 bytes, little endian. Neither waits.
int phux_send_hand(int sock, int fd, uint64_t number) {
    uint8_t bytes[8];
    for (int i = 0; i < 8; i++) bytes[i] = (uint8_t)(number >> (8 * i));
    struct iovec io = {bytes, sizeof bytes};
    union { char buf[CMSG_SPACE(sizeof(int))]; struct cmsghdr align; } room;
    memset(&room, 0, sizeof room);
    struct msghdr m = {0};
    m.msg_iov = &io, m.msg_iovlen = 1, m.msg_control = room.buf, m.msg_controllen = sizeof room.buf;
    struct cmsghdr *c = CMSG_FIRSTHDR(&m);
    c->cmsg_level = SOL_SOCKET, c->cmsg_type = SCM_RIGHTS, c->cmsg_len = CMSG_LEN(sizeof(int));
    memcpy(CMSG_DATA(c), &fd, sizeof(int));
    if (!is_quiet(sock)) return -1;
    ssize_t n;
    do n = sendmsg(sock, &m, QUIET | MSG_DONTWAIT); while (n < 0 && errno == EINTR);
    if (n >= 0 && n != sizeof bytes) errno = EPROTO;
    return n == sizeof bytes ? 0 : -1;
}

// Only one whole descriptor with a whole number counts. Of anything else nothing stays open, and it is EPROTO.
int phux_recv_hand(int sock, uint64_t *number) {
    uint8_t bytes[8];
    struct iovec io = {bytes, sizeof bytes};
    // With room for more, so that a second one is seen.
    union { char buf[CMSG_SPACE(4 * sizeof(int))]; struct cmsghdr align; } room;
    struct msghdr m = {0};
    m.msg_iov = &io, m.msg_iovlen = 1, m.msg_control = room.buf, m.msg_controllen = sizeof room.buf;
#ifdef __linux__
    int flags = MSG_DONTWAIT | MSG_CMSG_CLOEXEC;
#else
    int flags = MSG_DONTWAIT;
#endif
    ssize_t n;
    do n = recvmsg(sock, &m, flags); while (n < 0 && errno == EINTR);
    if (n < 0) return -1;
    int fd = -1, count = 0;
    for (struct cmsghdr *c = CMSG_FIRSTHDR(&m); c != NULL; c = CMSG_NXTHDR(&m, c)) {
        if (c->cmsg_level != SOL_SOCKET || c->cmsg_type != SCM_RIGHTS) continue;
        for (size_t at = 0; CMSG_LEN(at + sizeof(int)) <= c->cmsg_len; at += sizeof(int)) {
            if (fd >= 0) close(fd);
            memcpy(&fd, CMSG_DATA(c) + at, sizeof(int));
            count++;
        }
    }
    *number = 0;
    for (int i = 0; i < 8; i++) *number |= (uint64_t)bytes[i] << (8 * i);
    if (n == sizeof bytes && count == 1 && !(m.msg_flags & (MSG_CTRUNC | MSG_TRUNC)) && keep_to_us(fd) == 0) return fd;
    if (fd >= 0) close(fd);
    errno = n == 0 ? EPIPE : EPROTO;
    return -1;
}

// Bytes over a Unix socket that does not wait, and with the first of them a descriptor, unless `fd` is below 0.
int64_t phux_send_with(int sock, const uint8_t *bytes, uint64_t len, int fd) {
    struct iovec io = {(void *)bytes, len};
    union { char buf[CMSG_SPACE(sizeof(int))]; struct cmsghdr align; } room;
    memset(&room, 0, sizeof room);
    struct msghdr m = {0};
    m.msg_iov = &io, m.msg_iovlen = 1;
    if (fd >= 0) {
        m.msg_control = room.buf, m.msg_controllen = sizeof room.buf;
        struct cmsghdr *c = CMSG_FIRSTHDR(&m);
        c->cmsg_level = SOL_SOCKET, c->cmsg_type = SCM_RIGHTS, c->cmsg_len = CMSG_LEN(sizeof(int));
        memcpy(CMSG_DATA(c), &fd, sizeof(int));
    }
    if (!is_quiet(sock)) return -1;
    ssize_t n;
    do n = sendmsg(sock, &m, QUIET | MSG_DONTWAIT); while (n < 0 && errno == EINTR);
    return n;
}

// What is there, and the descriptors that came with it, as many as `fds` has room for. The rest of those is -1.
int64_t phux_recv_with(int sock, uint8_t *bytes, uint64_t len, int32_t *fds, uint64_t most) {
    enum { ROOM = 32 };
    struct iovec io = {bytes, len};
    union { char buf[CMSG_SPACE(ROOM * sizeof(int))]; struct cmsghdr align; } room;
    struct msghdr m = {0};
    m.msg_iov = &io, m.msg_iovlen = 1, m.msg_control = room.buf, m.msg_controllen = sizeof room.buf;
    for (uint64_t i = 0; i < most; i++) fds[i] = -1;
#ifdef __linux__
    int flags = MSG_DONTWAIT | MSG_CMSG_CLOEXEC;
#else
    int flags = MSG_DONTWAIT;
#endif
    ssize_t n;
    do n = recvmsg(sock, &m, flags); while (n < 0 && errno == EINTR);
    if (n < 0) return -1;
    uint64_t count = 0;
    for (struct cmsghdr *c = CMSG_FIRSTHDR(&m); c != NULL; c = CMSG_NXTHDR(&m, c)) {
        if (c->cmsg_level != SOL_SOCKET || c->cmsg_type != SCM_RIGHTS) continue;
        for (size_t at = 0; CMSG_LEN(at + sizeof(int)) <= c->cmsg_len; at += sizeof(int)) {
            int fd;
            memcpy(&fd, CMSG_DATA(c) + at, sizeof(int));
            if (count == most || keep_to_us(fd) != 0) close(fd); else fds[count++] = fd;
        }
    }
    return n;
}
