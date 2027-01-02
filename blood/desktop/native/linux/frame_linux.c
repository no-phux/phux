/* The frame of a window on a Wayland desktop that draws none, as GNOME's does not: `ui` resizes it from its edges
 * (patch 0021), and the app draws its buttons in the top left corner, where a Mac has its own. Elsewhere the
 * desktop frames the window and these answer that there is nothing to do. See ../app_native.h. */
#include "../app_native.h"

#include <stdbool.h>
#include <stdint.h>

/* As `ui`'s linux/ui_linux.h; a test of this package alone is without `ui`. */
enum { UI_FRAME_ASK = 0, UI_FRAME_MOVE, UI_FRAME_MINIMIZE, UI_FRAME_MAXIMIZE, UI_FRAME_CLOSE };
extern bool blood_linux_frame(uint64_t host, uint32_t what) __attribute__((weak));

/* Three buttons of 24 points, 4 apart, with 10 before them and 10 after; the title bar is as high as a frame's head. */
#define BUTTONS_WIDE 100u
#define TITLE_HIGH   30u

static bool frames_itself(uint64_t window) { return blood_linux_frame && blood_linux_frame(window, UI_FRAME_ASK); }

int32_t phux_native_title_room(uint64_t window, uint32_t center, uint32_t *wide, uint32_t *high) {
    (void)center;
    bool own = frames_itself(window);
    *wide = own ? BUTTONS_WIDE : 0u;
    *high = own ? TITLE_HIGH : 0u;
    return NATIVE_OK;
}

/* A press moves the window, as a title bar does; a double-click maximizes it or gives back its size. */
int32_t phux_native_title_press(uint64_t window, uint32_t clicks) {
    if (!frames_itself(window)) return NATIVE_OK;
    return blood_linux_frame(window, clicks % 2 == 0 ? UI_FRAME_MAXIMIZE : UI_FRAME_MOVE) ? NATIVE_OK : NATIVE_ERR_FAILED;
}

int32_t phux_native_frame(uint64_t window, uint32_t what) {
    if (what != UI_FRAME_MINIMIZE && what != UI_FRAME_MAXIMIZE) return NATIVE_ERR_INVALID_ARG;
    if (!frames_itself(window)) return NATIVE_ERR_UNSUPPORTED;
    return blood_linux_frame(window, what) ? NATIVE_OK : NATIVE_ERR_FAILED;
}
