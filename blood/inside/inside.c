/* The place in this program for phux-edge, which `blood-carried put edge` fills after the build, with Apple's signature
   already on it. tools/src/blood/carried.ts knows the layout. Blood has no constant as large as this. */
#include <errno.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#define ROOM (48u << 20)

struct place {
    char mark[32];
    /* The start of its SHA-256. */
    uint8_t hash[8];
    uint64_t length, room;
    uint8_t file[ROOM];
};
static_assert(offsetof(struct place, file) == 56);

/* Nothing is in it when it is built, and the compiler must not count on that. */
__attribute__((used)) static const struct place written = {
    .mark = {'p', 'h', 'u', 'x', ' ', 'c', 'a', 'r', 'r', 'i', 'e', 's', ' ', 'i', 't', 's',
             ' ', 'o', 'w', 'n', ' ', 'e', 'd', 'g', 'e', ' ', 'h', 'e', 'r', 'e', ':', '\n'},
    .room = ROOM,
};

static const struct place *place(void) {
    const struct place *at = &written;
    __asm__("" : "+r"(at));
    return at;
}

/* How long it is, and 0 if there is none. */
uint64_t phux_inside_size(void) { return place()->length <= ROOM ? place()->length : 0; }

uint64_t phux_inside_hash(void) {
    uint64_t hash = 0;
    for (int i = 0; i < 8; i++) hash = hash << 8 | place()->hash[i];
    return hash;
}

/* Whether a folder is this user's, and nobody else can put anything into it. */
int32_t phux_inside_is_own(int32_t folder) {
    struct stat is;
    return fstat(folder, &is) == 0 && S_ISDIR(is.st_mode) && is.st_uid == geteuid() && !(is.st_mode & 022);
}

/* Whether the open file is the edge that is in here, and a program of this user alone. */
int32_t phux_inside_same(int32_t file) {
    uint64_t size = phux_inside_size();
    struct stat is;
    if (fstat(file, &is) != 0 || !S_ISREG(is.st_mode) || is.st_uid != geteuid()) return 0;
    if ((is.st_mode & 07777) != 0700 || (uint64_t)is.st_size != size || size == 0) return 0;
    static _Thread_local uint8_t piece[1 << 16];
    for (uint64_t at = 0; at < size;) {
        ssize_t n = pread(file, piece, sizeof piece, (off_t)at);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0 || (uint64_t)n > size - at || memcmp(piece, place()->file + at, (size_t)n) != 0) return 0;
        at += (uint64_t)n;
    }
    return 1;
}

/* Writes it into a new file, and gives 0 or the error. */
int32_t phux_inside_write(int32_t file) {
    uint64_t size = phux_inside_size();
    for (uint64_t at = 0; at < size;) {
        ssize_t n = write(file, place()->file + at, (size_t)(size - at));
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) return n < 0 ? errno : ENOSPC;
        at += (uint64_t)n;
    }
    /* Whatever umask says. */
    if (fchmod(file, 0700) != 0 || fsync(file) != 0) return errno;
    return 0;
}
