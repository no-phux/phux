/* The picture on the clipboard, which only the connection of the window can read. */
#define _GNU_SOURCE
#include "clip_save.h"

/* `ui`'s, from ../../patches. A test of this package alone is without it. */
extern uint64_t blood_linux_clipboard_read_png(uint64_t host, uint8_t *out, uint64_t cap) __attribute__((weak));
extern uint64_t blood_linux_primary_read(uint64_t host, uint8_t *out, uint64_t cap) __attribute__((weak));
extern uint64_t blood_linux_primary_write(uint64_t host, const uint8_t *text, uint64_t len) __attribute__((weak));

uint64_t phux_native_selected_read(uint64_t window, uint8_t *out, uint64_t cap) {
    return blood_linux_primary_read ? blood_linux_primary_read(window, cap > 0 ? out : NULL, cap) : 0;
}

void phux_native_selected_write(uint64_t window, const uint8_t *text, uint64_t len) {
    if (blood_linux_primary_write) (void)blood_linux_primary_write(window, text, len);
}

int32_t phux_native_clipboard_save(uint64_t window, const uint8_t *path, uint64_t path_len) {
    if (!blood_linux_clipboard_read_png) return NATIVE_ERR_FAILED;
    uint64_t len = blood_linux_clipboard_read_png(window, NULL, 0);
    if (len == 0) return NATIVE_ERR_FAILED;
    uint8_t *png = malloc(len);
    if (png == NULL) return NATIVE_ERR_FAILED;
    int32_t rc = NATIVE_ERR_FAILED;
    if (blood_linux_clipboard_read_png(window, png, len) == len) rc = clip_save(path, path_len, png, len);
    free(png);
    return rc;
}
