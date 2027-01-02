// Descriptors from one process to another over a Unix socket.

#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#if defined(__APPLE__) && !defined(_DARWIN_C_SOURCE)
#define _DARWIN_C_SOURCE
#endif
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

static int keep_to_us(int fd) { return fcntl(fd, F_SETFD, FD_CLOEXEC); }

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

// A descriptor with its number in 8 bytes, little endian. Neither waits. Gives a copy, for who sends to keep until the
// other side has it: macOS may close a socket that is open in nothing but a message on its way.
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
    int copy = fcntl(fd, F_DUPFD_CLOEXEC, 0);
    if (copy < 0) return -1;
    ssize_t n;
    do n = sendmsg(sock, &m, QUIET | MSG_DONTWAIT); while (n < 0 && errno == EINTR);
    if (n == sizeof bytes) return copy;
    int why = n < 0 ? errno : EPROTO;
    close(copy);
    errno = why;
    return -1;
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
