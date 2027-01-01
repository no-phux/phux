/* Loads Apple's frameworks, in the one program that shows a tile (ARC only). See apple_mac.h. */
#import "apple_mac.h"

#include <dlfcn.h>
#include <stdio.h>

Mac mac;

static const char *const HOLD[] = {"AppKit", "ApplicationServices", "CoreMedia", "CoreVideo", "ImageIO", "ScreenCaptureKit", "VideoToolbox"};

static int g_loaded = 0;

static void *found(const char *name) {
    void *at = dlsym(RTLD_DEFAULT, name);
    if (at == NULL) g_loaded = 0;
    return at;
}

/* Once, before anything else here and before there is a second thread. 0 when this macOS lacks something. */
int32_t phux_window_loads(void) {
    if (g_loaded) return 1;
    for (size_t i = 0; i < sizeof(HOLD) / sizeof(HOLD[0]); i += 1) {
        char path[128];
        snprintf(path, sizeof(path), "/System/Library/Frameworks/%s.framework/%s", HOLD[i], HOLD[i]);
        if (dlopen(path, RTLD_LAZY | RTLD_GLOBAL) == NULL) return 0;
    }
    g_loaded = 1;
#define CALL(gives, name, ...) mac.name = (gives (*)(__VA_ARGS__))found(#name);
#define NAME(name) { void *at = found(#name); if (at != NULL) mac.name = *(__unsafe_unretained id *)at; }
    CALLS(CALL)
    NAMES(NAME)
    return g_loaded;
}
