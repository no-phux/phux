// Whether a socket that is handed to another process gets there when the sender closes its own copy at once.
// `hands N at-once|when-there BUSY LATE`: BUSY processes open and close other sockets meanwhile, and the other process
// takes each only after LATE microseconds. Something was sent into each before, and sockets that nobody closed are open.
#include <errno.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>

static int pass(int sock, int *fd, int out) {
    uint64_t number = 7;
    struct iovec io = {&number, sizeof number};
    union { char buf[CMSG_SPACE(sizeof(int))]; struct cmsghdr align; } room;
    memset(&room, 0, sizeof room);
    struct msghdr m = {0};
    m.msg_iov = &io, m.msg_iovlen = 1, m.msg_control = room.buf, m.msg_controllen = sizeof room.buf;
    struct cmsghdr *c = CMSG_FIRSTHDR(&m);
    if (out) {
        c->cmsg_level = SOL_SOCKET, c->cmsg_type = SCM_RIGHTS, c->cmsg_len = CMSG_LEN(sizeof(int));
        memcpy(CMSG_DATA(c), fd, sizeof(int));
        return sendmsg(sock, &m, 0) == sizeof number;
    }
    if (recvmsg(sock, &m, 0) <= 0 || (c = CMSG_FIRSTHDR(&m)) == NULL) return 0;
    memcpy(fd, CMSG_DATA(c), sizeof(int));
    return 1;
}

int main(int argc, char **argv) {
    int n = atoi(argv[1]), at_once = strcmp(argv[2], "at-once") == 0, busy = atoi(argv[3]), late = atoi(argv[4]), hands[2];
    pid_t all[65];
    signal(SIGPIPE, SIG_IGN);
    socketpair(AF_UNIX, SOCK_STREAM, 0, hands);
    if ((all[0] = fork()) == 0) {
        close(hands[0]);
        for (int fd; usleep((useconds_t)late), pass(hands[1], &fd, 0); close(fd)) {
            char had[2];
            if (recv(fd, had, 2, 0) == 2) (void)!write(fd, "x", 1);
        }
        _exit(0);
    }
    close(hands[1]);
    for (int i = 1; i <= busy; i++) if ((all[i] = fork()) == 0) {
        close(hands[0]);
        for (;;) { int two[2]; if (socketpair(AF_UNIX, SOCK_STREAM, 0, two) == 0) close(two[0]), close(two[1]); }
    }
    int lost = 0, unsent = 0;
    for (int i = 0; i < n; i++) {
        int two[2]; char byte;
        if (socketpair(AF_UNIX, SOCK_STREAM, 0, two) != 0) { perror("socketpair"); break; }
        (void)!write(two[0], "it", 2);
        if (!pass(hands[0], &two[1], 1)) unsent++;
        if (at_once) close(two[1]);
        if (!at_once) { if (recv(two[0], &byte, 1, MSG_PEEK) != 1) lost++; close(two[1]); }
        else if (read(two[0], &byte, 1) != 1) lost++;
        close(two[0]);
    }
    printf("%s, %d busy, %d us late: %d of %d lost, %d not sent\n", argv[2], busy, late, lost, n, unsent);
    for (int i = 0; i <= busy; i++) { kill(all[i], SIGKILL); waitpid(all[i], NULL, 0); }
    return 0;
}
