/* Writes a picture to a new file that only this user can read. */
#ifndef PHUX_CLIP_SAVE_H
#define PHUX_CLIP_SAVE_H

#include "app_native.h"

#include <errno.h>
#include <fcntl.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static bool clip_write_all(int fd, const uint8_t *bytes, size_t len) {
    while (len > 0) {
        ssize_t n = write(fd, bytes, len);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) return false;
        bytes += n;
        len -= (size_t)n;
    }
    return true;
}

static int32_t clip_save(const uint8_t *path, uint64_t path_len, const uint8_t *bytes, size_t len) {
    if (path == NULL || path_len == 0 || path_len > 4096 || memchr(path, 0, path_len) != NULL) return NATIVE_ERR_INVALID_ARG;
    char *name = strndup((const char *)path, path_len);
    if (name == NULL) return NATIVE_ERR_FAILED;
    int fd = open(name, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0600);
    bool wrote = fd >= 0 && clip_write_all(fd, bytes, len);
    if (fd >= 0 && close(fd) != 0) wrote = false;
    if (fd >= 0 && !wrote) (void)unlink(name);
    free(name);
    return wrote ? NATIVE_OK : NATIVE_ERR_FAILED;
}

#endif
