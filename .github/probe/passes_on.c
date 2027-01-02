// Stands in the place of a new phux: keeps a copy of what the server before it hands over, then becomes the real one.
// cc -DREAL='"/path/phux"' -DKEPT='"/path/file"'
#include <fcntl.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static void keep(int from) {
    char part[65536];
    ssize_t n;
    off_t at = 0;
    int to = open(KEPT, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0600);
    if (to < 0) return;
    // At a place of its own, so that the real one still reads from the start.
    while ((n = pread(from, part, sizeof part, at)) > 0 && write(to, part, (size_t)n) == n) at += n;
    close(to);
}

int main(int argc, char **argv) {
    for (int i = 1; i + 1 < argc; i++)
        if (!strcmp(argv[i], "--resume")) keep(atoi(argv[i + 1]));
    argv[0] = REAL;
    execv(REAL, argv);
    return 127;
}
